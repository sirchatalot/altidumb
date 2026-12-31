//! Finds a way for a wire where no simple route fits: around whatever would connect it to another net.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use super::links::{SLACK, inside, near};
use crate::handles::At;

/// How far apart the lines are that the way can take.
const STEP: i32 = 500_000;
/// How far around the two places to look, in steps.
const MARGIN: i32 = 24;
/// Lines each way. Wires that go further are searched with larger steps.
const MOST_LINES: i32 = 140;
/// What a corner costs, as a length. Fewer corners are easier to read than a short way.
const CORNER: i64 = 3_000_000;

/// What the way has to respect.
pub(super) struct Obstacles<'a> {
    /// Pins, ports and the like. The way can't touch them.
    pub spots: Vec<At>,
    /// Wires. The way can cross them, but neither can have a corner or an end on the other.
    pub wires: Vec<&'a [At]>,
}

/// Lines between and around two places, which have lines of their own.
fn lines(a: i32, b: i32) -> Option<Vec<i32>> {
    let far = a.abs_diff(b) / STEP.unsigned_abs();
    let times = (far as i32 + 2 * MARGIN) / MOST_LINES + 1;
    let step = STEP.checked_mul(times)?;
    let start = a.min(b).checked_sub(MARGIN * STEP)?;
    let end = a.max(b).checked_add(MARGIN * STEP)?;
    // On the grid that the place itself is on.
    let first = start + (a - start).rem_euclid(step);
    let mut all: Vec<i32> = (0..)
        .map_while(|n| first.checked_add(n * step))
        .take_while(|v| *v <= end)
        .collect();
    all.push(b);
    all.sort_unstable();
    all.dedup();
    Some(all)
}

/// The lines that are at a value, or nearly.
fn at_value(lines: &[i32], value: i32) -> std::ops::Range<usize> {
    let from = lines.partition_point(|v| *v < value.saturating_sub(SLACK));
    let to = lines.partition_point(|v| *v <= value.saturating_add(SLACK));
    from..to
}

/// The lines between two values, with those next to them.
fn between(lines: &[i32], a: i32, b: i32) -> std::ops::Range<usize> {
    let from = lines.partition_point(|v| *v < a.min(b).saturating_sub(SLACK));
    let to = lines.partition_point(|v| *v <= a.max(b).saturating_add(SLACK));
    from..to
}

struct Grid {
    xs: Vec<i32>,
    ys: Vec<i32>,
    /// For each crossing of two lines, whether the way can't go on from there to the right, and up.
    closed: Vec<[bool; 2]>,
    /// Where it can't have a corner.
    straight_only: Vec<bool>,
}

impl Grid {
    fn number(&self, x: usize, y: usize) -> usize {
        y * self.xs.len() + x
    }

    fn place(&self, number: usize) -> At {
        let width = self.xs.len();
        (self.xs[number % width], self.ys[number / width])
    }

    /// Closes what touches a point.
    fn close(&mut self, at: At) {
        // The step before a line ends at it, so it counts as well.
        let steps = |lines: &[i32], value: i32| {
            let end = lines.partition_point(|v| *v <= value.saturating_add(SLACK));
            let start = lines.partition_point(|v| *v < value.saturating_sub(SLACK));
            start.saturating_sub(1)..end
        };
        for y in at_value(&self.ys, at.1) {
            for x in steps(&self.xs, at.0) {
                let number = self.number(x, y);
                self.closed[number][0] = true;
            }
        }
        for x in at_value(&self.xs, at.0) {
            for y in steps(&self.ys, at.1) {
                let number = self.number(x, y);
                self.closed[number][1] = true;
            }
        }
    }

    /// Rules out corners on a line.
    fn cross(&mut self, a: At, b: At) {
        for y in between(&self.ys, a.1, b.1) {
            for x in between(&self.xs, a.0, b.0) {
                if inside((self.xs[x], self.ys[y]), a, b) {
                    let number = self.number(x, y);
                    self.straight_only[number] = true;
                }
            }
        }
    }
}

/// The way with the fewest corners for its length. `None` if there is none nearby.
pub(super) fn way(from: At, to: At, obstacles: &Obstacles) -> Option<Vec<At>> {
    let (xs, ys) = (lines(from.0, to.0)?, lines(from.1, to.1)?);
    let count = xs.len() * ys.len();
    let mut grid = Grid {
        xs,
        ys,
        closed: vec![[false; 2]; count],
        straight_only: vec![false; count],
    };
    // What is at either end is there whatever the way.
    let is_end = |at: At| near(at, from) || near(at, to);
    let points = obstacles.wires.iter().flat_map(|wire| wire.iter());
    for at in obstacles.spots.iter().chain(points) {
        if !is_end(*at) {
            grid.close(*at);
        }
    }
    for line in obstacles.wires.iter().flat_map(|wire| wire.windows(2)) {
        grid.cross(line[0], line[1]);
    }
    let (width, height) = (grid.xs.len(), grid.ys.len());
    let number = |at: At| {
        let (x, y) = (grid.xs.binary_search(&at.0), grid.ys.binary_search(&at.1));
        Some(grid.number(x.ok()?, y.ok()?))
    };
    let (start, goal) = (number(from)?, number(to)?);
    // By place and direction: along, or up and down.
    let mut best: Vec<[i64; 2]> = vec![[i64::MAX; 2]; count];
    let mut came: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    let mut open = BinaryHeap::new();
    for direction in [0, 1] {
        best[start][direction] = 0;
        open.push(Reverse((0, start, direction)));
    }
    while let Some(Reverse((cost, at, direction))) = open.pop() {
        if cost > best[at][direction] {
            continue;
        }
        if at == goal {
            let mut way = vec![grid.place(at)];
            let mut last = (at, direction);
            while let Some(before) = came.get(&last) {
                way.push(grid.place(before.0));
                last = *before;
            }
            way.reverse();
            return Some(super::links::simplify(way));
        }
        let mut go = |next: usize, direction: usize, cost: i64, from: (usize, usize)| {
            if cost < best[next][direction] {
                best[next][direction] = cost;
                came.insert((next, direction), from);
                open.push(Reverse((cost, next, direction)));
            }
        };
        if at != start && !grid.straight_only[at] {
            go(at, 1 - direction, cost + CORNER, (at, direction));
        }
        let (x, y) = (at % width, at / width);
        let steps = match direction {
            0 => [
                (x + 1 < width && !grid.closed[at][0]).then(|| at + 1),
                (x > 0 && !grid.closed[at - 1][0]).then(|| at - 1),
            ],
            _ => [
                (y + 1 < height && !grid.closed[at][1]).then(|| at + width),
                (y > 0 && !grid.closed[at - width][1]).then(|| at - width),
            ],
        };
        for next in steps.into_iter().flatten() {
            let (a, b) = (grid.place(at), grid.place(next));
            let length = i64::from(a.0.abs_diff(b.0)) + i64::from(a.1.abs_diff(b.1));
            go(next, direction, cost + length, (at, direction));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIL: i32 = 10_000;

    fn mils(points: &[At]) -> Vec<At> {
        points.iter().map(|p| (p.0 * MIL, p.1 * MIL)).collect()
    }

    #[test]
    fn ways_cross_wires_but_keep_off_their_corners_and_pins() {
        let [from, to] = mils(&[(0, 0), (1000, 0)])[..] else {
            unreachable!()
        };
        let free = Obstacles {
            spots: Vec::new(),
            wires: Vec::new(),
        };
        assert_eq!(way(from, to, &free).unwrap(), [from, to]);

        // Straight through a wire, because that doesn't connect to it.
        let across = mils(&[(500, -300), (500, 300)]);
        let crossed = Obstacles {
            spots: Vec::new(),
            wires: vec![&across],
        };
        assert_eq!(way(from, to, &crossed).unwrap(), [from, to]);

        // Not through a pin, nor where the wire has its corner, and without a corner on the wire.
        let bent = mils(&[(500, 300), (500, 0), (800, -300)]);
        let blocked = Obstacles {
            spots: mils(&[(300, 0), (0, 50), (1000, -50)]),
            wires: vec![&bent],
        };
        let found = way(from, to, &blocked).unwrap();
        assert_eq!((found[0], found[found.len() - 1]), (from, to));
        let on = |line: &[At], at: At| {
            line.windows(2)
                .any(|l| near(at, l[0]) || near(at, l[1]) || inside(at, l[0], l[1]))
        };
        assert!(blocked.spots.iter().all(|at| !on(&found, *at)), "{found:?}");
        assert!(bent.iter().all(|at| !on(&found, *at)), "{found:?}");
        assert!(found.iter().all(|at| !on(&bent, *at)), "{found:?}");
    }

    #[test]
    fn a_place_that_is_closed_in_has_no_way() {
        let spots = mils(&[(50, 0), (-50, 0), (0, 50), (0, -50)]);
        let obstacles = Obstacles {
            spots,
            wires: Vec::new(),
        };
        assert_eq!(way((0, 0), (1000 * MIL, 0), &obstacles), None);
    }
}
