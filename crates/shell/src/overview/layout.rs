//! Where the overview puts things. Pure geometry.

use platform::window_ops::Frame;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// Lays windows of the given sizes out in rows inside `area`, keeping their
/// order and proportions, all scaled by the same factor and never enlarged.
/// `label` is the room kept below each one.
pub fn grid(sizes: &[(f32, f32)], area: Frame, gap: f32, label: f32) -> Vec<Frame> {
    let mut best: Option<(f32, Vec<usize>)> = None;
    for count in 1..=sizes.len() {
        let rows = split(sizes, count);
        let scale = scale_for(sizes, &rows, area, gap, label);
        if best.as_ref().is_none_or(|(found, _)| scale > *found) {
            best = Some((scale, rows));
        }
    }
    let Some((scale, rows)) = best else {
        return Vec::new();
    };

    let height = |row: &[(f32, f32)]| scale * row.iter().map(|size| size.1).fold(0.0, f32::max);
    let mut start = 0;
    let rows: Vec<&[(f32, f32)]> = rows
        .iter()
        .map(|&length| {
            let row = &sizes[start..start + length];
            start += length;
            row
        })
        .collect();
    let total = rows.iter().map(|row| height(row) + label).sum::<f32>()
        + gap * rows.len().saturating_sub(1) as f32;

    let mut top = area.y + (area.height - total) / 2.0;
    let mut frames = Vec::with_capacity(sizes.len());
    for row in rows {
        let row_height = height(row);
        let width = scale * row.iter().map(|size| size.0).sum::<f32>()
            + gap * row.len().saturating_sub(1) as f32;
        let mut left = area.x + (area.width - width) / 2.0;
        for &(w, h) in row {
            let (w, h) = (w * scale, h * scale);
            frames.push(Frame {
                x: left,
                y: top + (row_height - h) / 2.0,
                width: w,
                height: h,
            });
            left += w + gap;
        }
        top += row_height + label + gap;
    }
    frames
}

/// Lengths of `count` consecutive rows whose widest one is as narrow as it can
/// be.
fn split(sizes: &[(f32, f32)], count: usize) -> Vec<usize> {
    let n = sizes.len();
    let width = |from: usize, to: usize| sizes[from..to].iter().map(|size| size.0).sum::<f32>();
    // `best[rows][end]`: the widest row when the first `end` windows take
    // `rows` rows, and where the last of those rows starts.
    let mut best = vec![vec![(f32::INFINITY, 0usize); n + 1]; count + 1];
    best[0][0] = (0.0, 0);
    for rows in 1..=count {
        for end in rows..=n {
            for start in rows - 1..end {
                let widest = best[rows - 1][start].0.max(width(start, end));
                if widest < best[rows][end].0 {
                    best[rows][end] = (widest, start);
                }
            }
        }
    }
    let mut lengths = vec![0; count];
    let mut end = n;
    for rows in (1..=count).rev() {
        let start = best[rows][end].1;
        lengths[rows - 1] = end - start;
        end = start;
    }
    lengths
}

fn scale_for(sizes: &[(f32, f32)], rows: &[usize], area: Frame, gap: f32, label: f32) -> f32 {
    let mut scale: f32 = 1.0;
    let mut heights = 0.0;
    let mut start = 0;
    for &length in rows {
        let row = &sizes[start..start + length];
        start += length;
        let width: f32 = row.iter().map(|size| size.0).sum();
        let room = area.width - gap * length.saturating_sub(1) as f32;
        scale = scale.min(room / width);
        heights += row.iter().map(|size| size.1).fold(0.0, f32::max);
    }
    let fixed = label * rows.len() as f32 + gap * rows.len().saturating_sub(1) as f32;
    scale.min((area.height - fixed) / heights).max(0.0)
}

/// The strip of desktops: `count` equal cards centred at the top of `area`, and
/// the "add" box of the same size right of the last one. Narrower than `size`
/// when the add box would not fit beside cards that stay centred.
pub fn strip(count: usize, area: Frame, size: (f32, f32), gap: f32) -> (Vec<Frame>, Frame) {
    let boxes = count as f32;
    let room = (area.width - gap * (boxes + 1.0)) / (boxes + 2.0);
    let width = size.0.min(room).max(0.0);
    let height = size.1 * width / size.0;
    let total = width * boxes + gap * count.saturating_sub(1) as f32;
    let left = area.x + (area.width - total) / 2.0;
    let at = |x: f32| Frame {
        x,
        y: area.y,
        width,
        height,
    };
    let cards = (0..count)
        .map(|index| at(left + index as f32 * (width + gap)))
        .collect();
    let add = if count == 0 {
        at(area.x + (area.width - width) / 2.0)
    } else {
        at(left + total + gap)
    };
    (cards, add)
}

/// The place a box dropped with its middle at `x` falls into: the one whose
/// middle is closest.
pub fn insertion(x: f32, slots: &[Frame]) -> usize {
    slots
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let near = |frame: &Frame| (frame.x + frame.width / 2.0 - x).abs();
            near(a).total_cmp(&near(b))
        })
        .map_or(0, |(index, _)| index)
}

/// `order` with the item at `from` taken out and put back at `to`, the ones in
/// between making room.
pub fn moved<T: Clone>(order: &[T], from: usize, to: usize) -> Vec<T> {
    let mut result = order.to_vec();
    if from < result.len() {
        let item = result.remove(from);
        result.insert(to.min(result.len()), item);
    }
    result
}

/// The biggest rectangle of `frame` that `cover` leaves free: all of it when
/// they do not meet, `None` when nothing is left.
pub fn uncovered(frame: Frame, cover: Frame) -> Option<Frame> {
    let (right, bottom) = (frame.x + frame.width, frame.y + frame.height);
    let (cover_right, cover_bottom) = (cover.x + cover.width, cover.y + cover.height);
    if cover.x >= right || cover_right <= frame.x || cover.y >= bottom || cover_bottom <= frame.y {
        return Some(frame);
    }
    let pieces = [
        Frame {
            width: cover.x - frame.x,
            ..frame
        },
        Frame {
            x: cover_right,
            width: right - cover_right,
            ..frame
        },
        Frame {
            height: cover.y - frame.y,
            ..frame
        },
        Frame {
            y: cover_bottom,
            height: bottom - cover_bottom,
            ..frame
        },
    ];
    pieces
        .into_iter()
        .filter(|piece| piece.width > 0.5 && piece.height > 0.5)
        .max_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))
}

/// A window's place on the screen drawn inside a miniature of that screen, cut
/// off at its edges. `None` when nothing of it is on the screen.
pub fn miniature(window: Frame, screen: (f32, f32), card: Frame) -> Option<Frame> {
    let left = window.x.max(0.0);
    let top = window.y.max(0.0);
    let right = (window.x + window.width).min(screen.0);
    let bottom = (window.y + window.height).min(screen.1);
    if right <= left || bottom <= top {
        return None;
    }
    let (sx, sy) = (card.width / screen.0, card.height / screen.1);
    Some(Frame {
        x: card.x + left * sx,
        y: card.y + top * sy,
        width: (right - left) * sx,
        height: (bottom - top) * sy,
    })
}

/// The rectangle `progress` of the way from `from` to `to`. Progress beyond 1
/// overshoots.
pub fn between(from: Frame, to: Frame, progress: f32) -> Frame {
    let mix = |a: f32, b: f32| a + (b - a) * progress;
    Frame {
        x: mix(from.x, to.x),
        y: mix(from.y, to.y),
        width: mix(from.width, to.width).max(0.0),
        height: mix(from.height, to.height).max(0.0),
    }
}

/// Ease-out that goes past the target by `overshoot` and comes back.
pub fn ease_out_back(time: f32, overshoot: f32) -> f32 {
    let t = time.clamp(0.0, 1.0) - 1.0;
    1.0 + (overshoot + 1.0) * t * t * t + overshoot * t * t
}

pub fn contains(frame: Frame, x: f32, y: f32) -> bool {
    x >= frame.x && x < frame.x + frame.width && y >= frame.y && y < frame.y + frame.height
}

/// The window an arrow key goes to: the closest one in that direction, or the
/// same one when there is none.
pub fn neighbor(frames: &[Frame], selected: usize, direction: Direction) -> usize {
    let center = |frame: &Frame| (frame.x + frame.width / 2.0, frame.y + frame.height / 2.0);
    let Some(from) = frames.get(selected).map(center) else {
        return selected;
    };
    frames
        .iter()
        .enumerate()
        .filter_map(|(index, frame)| {
            let to = center(frame);
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let (along, across) = match direction {
                Direction::Left => (-dx, dy.abs()),
                Direction::Right => (dx, dy.abs()),
                Direction::Up => (-dy, dx.abs()),
                Direction::Down => (dy, dx.abs()),
            };
            // Mostly sideways is not "up", and mostly upwards is not "left".
            let horizontal = matches!(direction, Direction::Left | Direction::Right);
            let row = !horizontal || across < frames[selected].height / 2.0;
            (index != selected && along > 0.5 && row).then_some((index, along + across * 2.0))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(selected, |(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Frame = Frame {
        x: 100.0,
        y: 200.0,
        width: 1200.0,
        height: 600.0,
    };

    fn overlap(a: Frame, b: Frame) -> bool {
        a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
    }

    /// The window together with the room for its label.
    fn with_label(frame: Frame, label: f32) -> Frame {
        Frame {
            height: frame.height + label,
            ..frame
        }
    }

    fn check(sizes: &[(f32, f32)]) -> Vec<Frame> {
        let frames = grid(sizes, AREA, 16.0, 24.0);
        assert_eq!(frames.len(), sizes.len());
        for (index, (&frame, &(w, h))) in frames.iter().zip(sizes).enumerate() {
            let whole = with_label(frame, 24.0);
            assert!(
                whole.x >= AREA.x - 0.01 && whole.y >= AREA.y - 0.01,
                "{whole:?}"
            );
            assert!(whole.x + whole.width <= AREA.x + AREA.width + 0.01);
            assert!(whole.y + whole.height <= AREA.y + AREA.height + 0.01);
            assert!((frame.width / frame.height - w / h).abs() < 0.01);
            assert!(frame.width <= w + 0.01);
            for other in &frames[index + 1..] {
                assert!(!overlap(whole, with_label(*other, 24.0)), "{index}");
            }
        }
        frames
    }

    #[test]
    fn windows_fit_without_overlapping() {
        check(&[(1600.0, 900.0), (800.0, 600.0), (600.0, 900.0)]);
        check(&[(1000.0, 700.0); 2]);
        check(&[(1920.0, 1080.0); 7]);
        check(&[
            (1200.0, 300.0),
            (300.0, 1200.0),
            (900.0, 900.0),
            (400.0, 200.0),
        ]);
        check(&[(800.0, 600.0); 30]);
        assert!(grid(&[], AREA, 16.0, 24.0).is_empty());
    }

    #[test]
    fn a_small_window_stays_its_size_in_the_middle() {
        let frames = check(&[(200.0, 100.0)]);
        assert_eq!(frames[0].width, 200.0);
        assert_eq!(frames[0].x, AREA.x + (AREA.width - 200.0) / 2.0);
    }

    #[test]
    fn many_windows_make_rows() {
        let frames = check(&[(1600.0, 900.0); 6]);
        assert!(frames[0].y < frames[5].y);
    }

    const STRIP: Frame = Frame {
        x: 0.0,
        y: 10.0,
        width: 1000.0,
        height: 200.0,
    };

    #[test]
    fn the_desktops_are_centred_and_the_add_box_is_beside_them() {
        let (cards, add) = strip(2, STRIP, (200.0, 100.0), 20.0);
        // The two cards, and not the add box, are in the middle.
        assert_eq!(
            (cards[0].x, cards[0].width, cards[1].x),
            (290.0, 200.0, 510.0)
        );
        assert_eq!(add.x, 730.0);
        assert_eq!((add.width, add.y), (200.0, 10.0));
        let (cards, _) = strip(3, STRIP, (200.0, 100.0), 20.0);
        let middle = (cards[0].x + cards[2].x + cards[2].width) / 2.0;
        assert!((middle - 500.0).abs() < 0.01);
    }

    #[test]
    fn many_desktops_shrink_until_the_add_box_fits() {
        let (cards, add) = strip(10, STRIP, (200.0, 100.0), 20.0);
        assert!(add.x + add.width <= 1000.01);
        assert!(cards[0].x >= -0.01);
        assert_eq!(cards[0].height, cards[0].width / 2.0);
        let middle = (cards[0].x + cards[9].x + cards[9].width) / 2.0;
        assert!((middle - 500.0).abs() < 0.01);
        // Nothing but the add box.
        let (cards, add) = strip(0, STRIP, (200.0, 100.0), 20.0);
        assert!(cards.is_empty());
        assert_eq!(add.x, 400.0);
    }

    #[test]
    fn a_dropped_card_falls_into_the_closest_place() {
        let (slots, _) = strip(4, STRIP, (100.0, 50.0), 20.0);
        assert_eq!(insertion(-500.0, &slots), 0);
        assert_eq!(insertion(5000.0, &slots), 3);
        let second = slots[1].x + slots[1].width / 2.0;
        assert_eq!(insertion(second + 5.0, &slots), 1);
        assert_eq!(insertion(second + 70.0, &slots), 2);
    }

    #[test]
    fn a_desktop_moves_over_as_many_places_as_asked() {
        let order = [1, 2, 3, 4, 5];
        assert_eq!(moved(&order, 0, 3), [2, 3, 4, 1, 5]);
        assert_eq!(moved(&order, 4, 0), [5, 1, 2, 3, 4]);
        assert_eq!(moved(&order, 2, 2), order);
        assert_eq!(moved(&order, 1, 99), [1, 3, 4, 5, 2]);
        assert_eq!(moved(&order, 9, 0), order);
    }

    #[test]
    fn what_a_card_covers_is_cut_off_the_card_beside() {
        let frame = Frame {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0,
        };
        let cover = |x: f32, y: f32| Frame {
            x,
            y,
            width: 40.0,
            height: 50.0,
        };
        // Far away: all of it.
        assert_eq!(uncovered(frame, cover(200.0, 0.0)), Some(frame));
        // Over its right end: the left part stays.
        let left = uncovered(frame, cover(70.0, 0.0)).unwrap();
        assert_eq!((left.x, left.width), (0.0, 70.0));
        // Over its left end: the right part stays.
        let right = uncovered(frame, cover(-10.0, 0.0)).unwrap();
        assert_eq!((right.x, right.width), (30.0, 70.0));
        // Over all of it.
        let whole = Frame {
            width: 200.0,
            ..cover(-50.0, 0.0)
        };
        assert_eq!(uncovered(frame, whole), None);
    }

    #[test]
    fn a_miniature_is_cut_at_the_screen_edges() {
        let card = Frame {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 50.0,
        };
        let window = Frame {
            x: -100.0,
            y: 250.0,
            width: 600.0,
            height: 500.0,
        };
        assert_eq!(
            miniature(window, (1000.0, 500.0), card),
            Some(Frame {
                x: 10.0,
                y: 45.0,
                width: 50.0,
                height: 25.0
            })
        );
        let away = Frame {
            x: 2000.0,
            ..window
        };
        assert_eq!(miniature(away, (1000.0, 500.0), card), None);
    }

    #[test]
    fn arrows_move_between_windows() {
        let frames = grid(&[(1600.0, 900.0); 4], AREA, 16.0, 24.0);
        assert_eq!(neighbor(&frames, 0, Direction::Right), 1);
        assert_eq!(neighbor(&frames, 1, Direction::Left), 0);
        assert_eq!(neighbor(&frames, 0, Direction::Down), 2);
        assert_eq!(neighbor(&frames, 3, Direction::Up), 1);
        assert_eq!(neighbor(&frames, 0, Direction::Left), 0);
    }

    #[test]
    fn easing_starts_at_the_start_and_ends_at_the_end() {
        assert!(ease_out_back(0.0, 0.8).abs() < 0.001);
        assert!((ease_out_back(1.0, 0.8) - 1.0).abs() < 0.001);
        assert!(ease_out_back(0.7, 0.8) > 1.0);
    }
}
