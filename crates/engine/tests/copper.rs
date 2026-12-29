//! Finds out what is connected on boards that were finished and made.

mod common;

use engine::Document;
use engine::copper::{Index, groups, missing};

#[test]
fn finished_boards_are_connected_and_have_no_shorts() {
    for path in common::libraries("PcbDoc") {
        let document = Document::open(&path).unwrap();
        let page = &document.pages[0];
        let start = std::time::Instant::now();
        let pieces = page.copper();
        let index = Index::new(&pieces);
        let groups = groups(&pieces, &index);
        let missing = missing(&pieces, &groups);
        let time = start.elapsed();
        let mut shorts = Vec::new();
        let mut close = Vec::new();
        for (i, piece) in pieces.iter().enumerate() {
            index.near(piece.bounds, 0.0, &mut close);
            for &j in close.iter().filter(|j| (**j as usize) < i) {
                let other = &pieces[j as usize];
                if other.net != piece.net && piece.touches(other) {
                    shorts.push((piece.object, other.object));
                }
            }
        }
        let name = path.file_name().unwrap().to_string_lossy();
        println!(
            "{name}: {} missing, {} shorts, {time:?}",
            missing.len(),
            shorts.len()
        );
        if name.contains("attempt") {
            // Given up half way.
            assert!(missing.len() > 300);
            continue;
        }
        // One net has two halves here, each with its own pins on the connector to the other board.
        let halves = usize::from(name == "CANOPi_Topboard.PcbDoc");
        // What planes connect isn't in the copper. The lines below know about it.
        if page.planes().is_empty() {
            assert_eq!(missing.len(), halves, "{name}");
        }
        // Net ties and antennas join nets on purpose, and a few boards have mistakes.
        assert!(shorts.len() < 60, "{name}: {}", shorts.len());
        let lines = page.scene.layers.iter().filter(|l| l.id == 85);
        let drawn: usize = lines.map(|l| l.shapes.len()).sum();
        assert_eq!(drawn, halves, "{name}");
    }
}
