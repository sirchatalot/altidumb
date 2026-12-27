use crate::{NO_OBJECT, Point, Scene};

/// An object under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub object: u32,
    /// Index into [`Scene::layers`].
    pub layer: usize,
}

impl Scene {
    /// Objects within `reach` of `at`, topmost first and each listed once. Only layers that
    /// `visible` accepts take part. The point is relative to the origin.
    pub fn hit(&self, at: Point, reach: f32, visible: impl Fn(usize) -> bool) -> Vec<Hit> {
        let mut found: Vec<Hit> = Vec::new();
        let mut add = |object: u32, layer: usize| {
            if object != NO_OBJECT && !found.iter().any(|h| h.object == object) {
                found.push(Hit { object, layer });
            }
        };
        let near = |b: [f32; 4]| {
            at[0] >= b[0] - reach
                && at[0] <= b[2] + reach
                && at[1] >= b[1] - reach
                && at[1] <= b[3] + reach
        };
        for picture in self
            .pictures
            .iter()
            .filter(|p| p.before == self.layers.len())
        {
            if near(picture.bounds) {
                add(picture.object, self.layers.len().saturating_sub(1));
            }
        }
        for (index, layer) in self.layers.iter().enumerate().rev() {
            if visible(index) {
                for shape in layer.shapes.iter().rev() {
                    if near(shape.bounds()) && shape.distance(at) <= reach {
                        add(shape.object, index);
                    }
                }
            }
            for picture in self.pictures.iter().filter(|p| p.before == index) {
                if near(picture.bounds) {
                    add(picture.object, index);
                }
            }
        }
        found
    }

    /// Objects in a rectangle (left, bottom, right, top). With `touching`, an object counts if
    /// any part is inside; without it, all of the object's visible parts must be.
    pub fn in_rect(
        &self,
        rect: [f32; 4],
        touching: bool,
        visible: impl Fn(usize) -> bool,
    ) -> Vec<u32> {
        let mut inside = std::collections::BTreeMap::new();
        let mut add = |object: u32, b: [f32; 4]| {
            if object == NO_OBJECT {
                return;
            }
            let (any, all) = inside.entry(object).or_insert((false, true));
            *any |= b[0] <= rect[2] && b[2] >= rect[0] && b[1] <= rect[3] && b[3] >= rect[1];
            *all &= b[0] >= rect[0] && b[2] <= rect[2] && b[1] >= rect[1] && b[3] <= rect[3];
        };
        for (_, layer) in self.layers.iter().enumerate().filter(|(i, _)| visible(*i)) {
            for shape in &layer.shapes {
                add(shape.object, shape.bounds());
            }
        }
        for picture in &self.pictures {
            add(picture.object, picture.bounds);
        }
        let wanted = |&(_, (any, all)): &(u32, (bool, bool))| if touching { any } else { all };
        inside
            .into_iter()
            .filter(wanted)
            .map(|(object, _)| object)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Layer, NO_OBJECT, Scene, Shape};

    fn scene() -> Scene {
        let line = |y: f32, object| Shape::line([0.0, y], [100.0, y], 10.0, [255; 4], object);
        Scene {
            layers: vec![
                Layer {
                    id: 0,
                    shapes: vec![line(0.0, NO_OBJECT), line(0.0, 1), line(0.0, 2)],
                },
                Layer {
                    id: 1,
                    shapes: vec![line(8.0, 3)],
                },
            ],
            ..Scene::default()
        }
    }

    #[test]
    fn topmost_comes_first_and_scenery_is_ignored() {
        let objects = |at, visible: fn(usize) -> bool| {
            scene()
                .hit(at, 0.0, visible)
                .iter()
                .map(|h| h.object)
                .collect::<Vec<_>>()
        };
        assert_eq!(objects([50.0, 4.0], |_| true), [3, 2, 1]);
        assert_eq!(objects([50.0, 4.0], |layer| layer == 0), [2, 1]);
        assert!(objects([50.0, 40.0], |_| true).is_empty());
    }

    #[test]
    fn rectangle_selects_inside_or_touching() {
        let rect = [40.0, -20.0, 200.0, 5.0];
        assert!(scene().in_rect(rect, false, |_| true).is_empty());
        assert_eq!(scene().in_rect(rect, true, |_| true), [1, 2, 3]);
        assert_eq!(
            scene().in_rect([-10.0, -10.0, 110.0, 6.0], false, |_| true),
            [1, 2]
        );
    }
}
