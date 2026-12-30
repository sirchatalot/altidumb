//! What is on a board, and so goes along when all of it is moved.

use std::collections::{BTreeSet, HashMap};

use crate::Page;
use crate::copper::bounds;

/// Dimensions of the edge begin a little outside of it, in mils.
const BESIDE: f64 = 25.0;

/// Whether something with these bounds is on a board with those. Parts can reach over the edge, but a frame around
/// the board isn't on it.
fn is_on([left, bottom, right, top]: [f64; 4], board: [f64; 4]) -> bool {
    let is_near = left <= board[2] + BESIDE
        && right >= board[0] - BESIDE
        && bottom <= board[3] + BESIDE
        && top >= board[1] - BESIDE;
    let is_wider = right - left > board[2] - board[0] + 2.0 * BESIDE;
    let is_higher = top - bottom > board[3] - board[1] + 2.0 * BESIDE;
    is_near && !(is_wider && is_higher)
}

impl Page {
    /// The objects that are on the board, each component as one. What is drawn beside the board isn't among them, but what
    /// nobody sees is, such as regions without any width.
    pub(crate) fn on_board(&self) -> Vec<u32> {
        let Some(border) = self.edges().first().map(|ring| bounds(ring)) else {
            return Vec::new();
        };
        let mut areas: HashMap<u32, [f32; 4]> = HashMap::new();
        for shape in self.scene.layers.iter().flat_map(|l| &l.shapes) {
            if self.object(shape.object).is_none() {
                continue;
            }
            let object = self.whole(shape.object);
            let own = shape.bounds();
            let area = areas.entry(object).or_insert(own);
            *area = scene::join(*area, own);
        }
        let all: BTreeSet<u32> = (0..self.objects.len() as u32)
            .map(|object| self.whole(object))
            .collect();
        let is_here = |object: &u32| {
            let area = areas.get(object);
            area.is_none_or(|area| is_on(area.map(f64::from), border))
        };
        all.into_iter().filter(is_here).collect()
    }

    /// What an object moves with, such as its component, or itself.
    fn whole(&self, object: u32) -> u32 {
        let array = self.content.array_of(object);
        let owner = array.or_else(|| self.object(object)?.owner);
        owner.unwrap_or(object)
    }

    /// Whether an outline, such as that of a polygon without copper, is on the board.
    pub(crate) fn has_on_board(&self, outline: &[[f64; 2]]) -> bool {
        let border = self.edges().first().map(|ring| bounds(ring));
        border.is_some_and(|border| !outline.is_empty() && is_on(bounds(outline), border))
    }
}

#[cfg(test)]
mod tests {
    use super::is_on;

    #[test]
    fn frames_and_what_is_beside_the_board_stay() {
        let board = [0.0, 0.0, 1000.0, 500.0];
        assert!(is_on([-50.0, 100.0, 80.0, 200.0], board));
        assert!(is_on([-500.0, 100.0, 2000.0, 110.0], board));
        assert!(!is_on([-500.0, -500.0, 2000.0, 2000.0], board));
        assert!(!is_on([1100.0, 0.0, 1200.0, 500.0], board));
        // A dimension of its width.
        assert!(is_on([0.0, 510.0, 1000.0, 700.0], board));
    }
}
