//! Icons that come to the dock grow in, and icons that leave shrink away,
//! while the others move over. Pure logic: the view only asks how much of its
//! slot each icon has. Icons are told apart by their keys.

use std::time::{Duration, Instant};

use super::apps::{Entry, Kind};

/// An icon that is growing in.
#[derive(Debug, Clone)]
struct Coming {
    key: String,
    since: Instant,
}

/// An icon that is shrinking away, still drawn where it stood.
#[derive(Debug, Clone)]
pub struct Going {
    /// Its place among the icons that were there.
    pub at: usize,
    pub entry: Entry,
    since: Instant,
}

/// What to draw in a place of the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    /// The icon `entries[index]`.
    Real(usize),
    /// The icon in `going[index]`.
    Gone(usize),
}

#[derive(Debug, Default)]
pub struct Glide {
    coming: Vec<Coming>,
    going: Vec<Going>,
}

/// How much of the way, 0 to 1: fast at first, then settling.
fn eased(since: Instant, now: Instant, duration: Duration) -> f32 {
    if duration.is_zero() {
        return 1.0;
    }
    let t = (now.saturating_duration_since(since).as_secs_f32() / duration.as_secs_f32()).min(1.0);
    1.0 - (1.0 - t).powi(3)
}

impl Glide {
    /// Takes note of what changed between two lists of icons.
    pub fn note(&mut self, old: &[Entry], new: &[Entry], now: Instant) {
        let has = |list: &[Entry], key: &str| list.iter().any(|e| e.key == key);
        // Lines are thin and come at once.
        for entry in new
            .iter()
            .filter(|e| e.kind != Kind::Separator && !has(old, &e.key))
        {
            // One that was on its way out and is back does not start again.
            self.going.retain(|going| going.entry.key != entry.key);
            self.coming.push(Coming {
                key: entry.key.clone(),
                since: now,
            });
        }
        for (at, entry) in old
            .iter()
            .enumerate()
            .filter(|(_, e)| e.kind != Kind::Separator && !has(new, &e.key))
        {
            self.coming.retain(|coming| coming.key != entry.key);
            self.going.push(Going {
                at,
                entry: entry.clone(),
                since: now,
            });
        }
    }

    /// How much of its slot the icon with `key` has: 1 when it is all there.
    pub fn fraction(&self, key: &str, now: Instant, duration: Duration) -> f32 {
        self.coming
            .iter()
            .find(|coming| coming.key == key)
            .map_or(1.0, |coming| eased(coming.since, now, duration))
    }

    pub fn going(&self) -> &[Going] {
        &self.going
    }

    /// How much of its slot a leaving icon still has.
    pub fn remaining(&self, going: &Going, now: Instant, duration: Duration) -> f32 {
        1.0 - eased(going.since, now, duration)
    }

    /// The row in the order it is drawn: the leaving icons in the places they
    /// had, among the ones that are there.
    pub fn order(&self, len: usize) -> Vec<Item> {
        let mut row = Vec::new();
        for index in 0..=len {
            for (gone, going) in self.going.iter().enumerate() {
                if going.at.min(len) == index {
                    row.push(Item::Gone(gone));
                }
            }
            if index < len {
                row.push(Item::Real(index));
            }
        }
        row
    }

    /// Slots more (or fewer) than the icons that are there, for the width.
    pub fn slack(&self, now: Instant, duration: Duration) -> f32 {
        let coming: f32 = self
            .coming
            .iter()
            .map(|coming| eased(coming.since, now, duration) - 1.0)
            .sum();
        let going: f32 = self
            .going
            .iter()
            .map(|going| self.remaining(going, now, duration))
            .sum();
        coming + going
    }

    /// Whether anything is still moving. Done icons are dropped.
    pub fn active(&mut self, now: Instant, duration: Duration) -> bool {
        let over = |since: Instant| now.saturating_duration_since(since) >= duration;
        self.coming.retain(|coming| !over(coming.since));
        self.going.retain(|going| !over(going.since));
        !self.coming.is_empty() || !self.going.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIME: Duration = Duration::from_millis(200);

    fn entry(name: &str) -> Entry {
        Entry {
            key: name.into(),
            target: config::AppTarget::Uri { uri: name.into() },
            pinned: false,
            windows: Vec::new(),
            kind: Kind::App,
        }
    }

    fn target(name: &str) -> &str {
        name
    }

    #[test]
    fn a_new_icon_grows_from_nothing() {
        let start = Instant::now();
        let mut glide = Glide::default();
        glide.note(&[entry("a")], &[entry("a"), entry("b")], start);
        assert_eq!(glide.fraction(target("b"), start, TIME), 0.0);
        let half = glide.fraction(target("b"), start + TIME / 2, TIME);
        assert!(half > 0.5 && half < 1.0, "{half}");
        assert_eq!(glide.fraction(target("b"), start + TIME, TIME), 1.0);
        // The one that was there is not touched.
        assert_eq!(glide.fraction(target("a"), start, TIME), 1.0);
        assert!(glide.slack(start, TIME) < -0.99);
    }

    #[test]
    fn a_leaving_icon_keeps_its_place_while_it_shrinks() {
        let start = Instant::now();
        let mut glide = Glide::default();
        glide.note(
            &[entry("a"), entry("b"), entry("c")],
            &[entry("a"), entry("c")],
            start,
        );
        assert_eq!(
            glide.order(2),
            [Item::Real(0), Item::Gone(0), Item::Real(1)]
        );
        let gone = &glide.going()[0];
        assert_eq!(glide.remaining(gone, start, TIME), 1.0);
        assert_eq!(glide.remaining(gone, start + TIME, TIME), 0.0);
        assert!((glide.slack(start, TIME) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_leaving_icon_at_the_end_is_drawn_last() {
        let mut glide = Glide::default();
        glide.note(&[entry("a"), entry("b")], &[entry("a")], Instant::now());
        assert_eq!(glide.order(1), [Item::Real(0), Item::Gone(0)]);
    }

    #[test]
    fn finished_icons_are_dropped() {
        let start = Instant::now();
        let mut glide = Glide::default();
        glide.note(&[entry("a")], &[entry("b")], start);
        assert!(glide.active(start + TIME / 2, TIME));
        assert!(!glide.active(start + TIME, TIME));
        assert!(glide.going().is_empty());
        assert_eq!(glide.slack(start + TIME, TIME), 0.0);
        assert_eq!(glide.order(1), [Item::Real(0)]);
    }

    #[test]
    fn an_icon_that_returns_stops_shrinking() {
        let start = Instant::now();
        let mut glide = Glide::default();
        glide.note(&[entry("a")], &[], start);
        glide.note(&[], &[entry("a")], start + TIME / 4);
        assert!(glide.going().is_empty());
    }

    #[test]
    fn moving_icons_about_is_no_change() {
        let mut glide = Glide::default();
        glide.note(
            &[entry("a"), entry("b")],
            &[entry("b"), entry("a")],
            Instant::now(),
        );
        assert!(glide.going().is_empty());
        assert_eq!(glide.fraction(target("a"), Instant::now(), TIME), 1.0);
    }
}
