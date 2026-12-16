//! Recordings of real movements in `tests/data`. A recording's name begins with
//! what it must be recognised as, e.g. `swipe3-left-1.txt` or `nothing-2.txt`.

use std::path::Path;

use gestures::{Direction, Event, Gesture, Recognizer, replay};

fn expected(name: &str) -> Option<Option<Gesture>> {
    let swipe = |fingers, direction| Some(Some(Gesture::Swipe { fingers, direction }));
    let mut parts = name.split('-');
    match parts.next()? {
        "nothing" => Some(None),
        "pinch" => Some(Some(Gesture::Pinch)),
        "spread" => Some(Some(Gesture::Spread)),
        "edge" => Some(Some(Gesture::EdgeSwipe)),
        kind @ ("swipe3" | "swipe4") => {
            let fingers = if kind == "swipe3" { 3 } else { 4 };
            match parts.next()? {
                "left" => swipe(fingers, Direction::Left),
                "right" => swipe(fingers, Direction::Right),
                "up" => swipe(fingers, Direction::Up),
                "down" => swipe(fingers, Direction::Down),
                _ => None,
            }
        }
        _ => None,
    }
}

#[test]
fn recordings_are_recognised_as_their_names_say() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    for entry in std::fs::read_dir(directory).expect("tests/data") {
        let path = entry.expect("a readable entry").path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some(name) = name.strip_suffix(".txt") else {
            continue;
        };
        let wanted = expected(name).unwrap_or_else(|| panic!("{name}: unknown kind"));
        let text = std::fs::read_to_string(&path).expect("a readable recording");
        let frames = replay::parse(&text).unwrap_or_else(|line| panic!("{name}: bad line {line}"));

        let mut recognizer = Recognizer::default();
        let begun: Vec<Gesture> = frames
            .iter()
            .flat_map(|frame| recognizer.feed(frame))
            .filter_map(|event| match event {
                Event::Begin(gesture) => Some(gesture),
                _ => None,
            })
            .collect();
        let wanted: Vec<Gesture> = wanted.into_iter().collect();
        assert_eq!(begun, wanted, "{name}");
    }
}
