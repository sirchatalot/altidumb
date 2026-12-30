//! What is different between two drawings of a page, so that the canvas can keep the rest. Edits change little, while a
//! large board has a million shapes.
//!
//! Objects are numbered from the start of the page, so most shapes have another number after something was added. That is
//! why a stretch of shapes can be kept with its numbers shifted.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::{Layer, Scene, Shape};

/// Stands for shapes that the older drawing doesn't have.
const NEW: u32 = u32::MAX;

/// Shapes that follow each other in the older drawing and the newer one, or that only the newer one has.
#[derive(Debug, PartialEq)]
struct Stretch {
    /// Where they are in the older drawing, or [`NEW`].
    from: u32,
    count: u32,
    /// What to add to the numbers of their objects, going around at the end.
    shift: u32,
}

impl Scene {
    /// Packs what is different from an older drawing. All numbers are little-endian and 32 bits wide:
    ///
    /// - layer count, then for each layer: id, index in the older drawing or `u32::MAX`, shape count, stretch count,
    ///   stretches (from or `u32::MAX`, count, shift), and the shapes of those that are new
    /// - whether the pictures are the same, and if not, the pictures as in [`Scene::encode`]
    pub fn encode_since(&self, older: &Scene) -> Vec<u8> {
        let layers: Vec<Vec<u8>> = std::thread::scope(|scope| {
            let work: Vec<_> = self
                .layers
                .iter()
                .map(|layer| scope.spawn(|| encode_layer(layer, older)))
                .collect();
            let done = work.into_iter().map(|w| w.join().unwrap_or_default());
            done.collect()
        });
        let mut out = (self.layers.len() as u32).to_le_bytes().to_vec();
        out.extend(layers.into_iter().flatten());
        let has_same = self.pictures.len() == older.pictures.len()
            && self
                .pictures
                .iter()
                .zip(&older.pictures)
                .all(|(a, b)| (a.before, a.bounds) == (b.before, b.bounds) && a.data == b.data);
        out.extend_from_slice(&u32::from(has_same).to_le_bytes());
        if !has_same {
            self.encode_pictures(&mut out);
        }
        out
    }
}

fn encode_layer(layer: &Layer, older: &Scene) -> Vec<u8> {
    let index = older.layers.iter().position(|l| l.id == layer.id);
    let before = index.map_or(&[][..], |i| &older.layers[i].shapes);
    let stretches = compare(before, &layer.shapes);
    let mut out = Vec::new();
    let mut word = |value: u32| out.extend_from_slice(&value.to_le_bytes());
    word(layer.id as u32);
    word(index.map_or(NEW, |i| i as u32));
    word(layer.shapes.len() as u32);
    word(stretches.len() as u32);
    for stretch in &stretches {
        word(stretch.from);
        word(stretch.count);
        word(stretch.shift);
    }
    let mut at = 0;
    for stretch in &stretches {
        let end = at + stretch.count as usize;
        if stretch.from == NEW {
            for shape in &layer.shapes[at..end] {
                shape.write(&mut out);
            }
        }
        at = end;
    }
    out
}

/// Which shapes of `new` are in `old`, in stretches as long as possible.
fn compare(old: &[Shape], new: &[Shape]) -> Vec<Stretch> {
    let mut stretches: Vec<Stretch> = Vec::new();
    // Where shapes are in the older drawing. Made only if something changed, and not for what is the same at the end.
    let mut places: Option<HashMap<u64, u32, BuildHasherDefault<Ready>>> = None;
    let mut next = 0;
    for (at, shape) in new.iter().enumerate() {
        let follows = old.get(next).is_some_and(|o| o.looks_like(shape));
        let from = if follows {
            Some(next)
        } else {
            let places = places.get_or_insert_with(|| {
                let same = old[next..].iter().rev().zip(new[at..].iter().rev());
                let same = same.take_while(|(a, b)| a.looks_like(b)).count();
                // One more, with which the end begins again.
                let end = (old.len() - same + 1).min(old.len());
                // Of shapes that look the same, the first counts.
                let all = old[..end].iter().enumerate().rev();
                all.map(|(i, s)| (s.looks(), i as u32)).collect()
            });
            let found = places.get(&shape.looks()).map(|i| *i as usize);
            found.filter(|i| old[*i].looks_like(shape))
        };
        let (from, shift) = match from {
            Some(i) => {
                next = i + 1;
                (i as u32, shape.object.wrapping_sub(old[i].object))
            }
            None => (NEW, 0),
        };
        match stretches.last_mut() {
            Some(last)
                if (last.from == NEW && from == NEW)
                    || (last.from != NEW
                        && from == last.from + last.count
                        && shift == last.shift) =>
            {
                last.count += 1;
            }
            _ => stretches.push(Stretch {
                from,
                count: 1,
                shift,
            }),
        }
    }
    stretches
}

/// Takes numbers that are well mixed already.
#[derive(Default)]
struct Ready(u64);

impl Hasher for Ready {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_u64(self.0.rotate_left(8) ^ u64::from(*byte));
        }
    }
    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NO_OBJECT;

    fn disc(x: f32, object: u32) -> Shape {
        Shape::disc([x, 0.0], 10.0, [255; 4], object)
    }

    /// Puts the newer drawing together from the older one, as the canvas does.
    fn follow(old: &[Shape], new: &[Shape]) -> (Vec<Shape>, usize) {
        let (mut all, mut fresh) = (Vec::new(), 0);
        for Stretch { from, count, shift } in compare(old, new) {
            if from == NEW {
                fresh += count as usize;
                all.extend_from_slice(&new[all.len()..][..count as usize]);
                continue;
            }
            for shape in &old[from as usize..][..count as usize] {
                let mut shape = *shape;
                shape.object = shape.object.wrapping_add(shift);
                all.push(shape);
            }
        }
        (all, fresh)
    }

    #[test]
    fn what_stays_is_kept_with_other_numbers() {
        let old: Vec<Shape> = (0..1000).map(|i| disc(i as f32, i)).collect();
        // One more object at the start, one gone, and one moved.
        let mut new = vec![disc(-5.0, 0)];
        new.extend((0..1000).filter(|i| *i != 500).map(|i| {
            let x = if i == 700 { 0.5 } else { i as f32 };
            disc(x, if i > 500 { i } else { i + 1 })
        }));
        let (all, fresh) = follow(&old, &new);
        assert_eq!(all, new);
        assert_eq!(fresh, 2);
        assert_eq!(compare(&old, &new).len(), 5);
    }

    #[test]
    fn equal_drawings_are_one_stretch() {
        let old: Vec<Shape> = (0..10).map(|i| disc(i as f32, NO_OBJECT)).collect();
        let whole = Stretch {
            from: 0,
            count: 10,
            shift: 0,
        };
        assert_eq!(compare(&old, &old), [whole]);
        assert!(compare(&old, &[]).is_empty());
        assert_eq!(follow(&[], &old), (old, 10));
    }

    #[test]
    fn shapes_that_look_the_same_dont_confuse_it() {
        let old: Vec<Shape> = (0..300).map(|i| disc((i % 3) as f32, i)).collect();
        let mut new = old.clone();
        new.rotate_left(100);
        new.insert(50, disc(9.0, 7));
        assert_eq!(follow(&old, &new), (new, 1));
    }
}
