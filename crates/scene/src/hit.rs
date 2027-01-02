use std::collections::BTreeMap;

use crate::{NO_OBJECT, Point, Scene, Shape};

/// An object under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub object: u32,
    /// Index into [`Scene::layers`].
    pub layer: usize,
}

/// Uniform spatial grid and precomputed per-object bounds for fast hit-testing and selection queries.
#[derive(Debug)]
pub struct HitIndex {
    layers: Vec<LayerGrid>,
    object_bounds: Vec<Option<[f32; 4]>>,
}

#[derive(Debug)]
struct LayerGrid {
    bounds: Vec<[f32; 4]>,
    min_x: f32,
    min_y: f32,
    inv_w: f32,
    inv_h: f32,
    cols: usize,
    rows: usize,
    cells: Vec<Vec<usize>>,
    large: Vec<usize>,
}

impl LayerGrid {
    const MIN_SHAPES: usize = 128;
    const GRID_SIDE: usize = 64;
    const MAX_CELLS_PER_SHAPE: usize = 16;

    fn build(shapes: &[Shape]) -> Self {
        let mut bounds = Vec::with_capacity(shapes.len());
        let mut overall: Option<[f32; 4]> = None;
        for shape in shapes {
            let b = shape.bounds();
            bounds.push(b);
            overall = Some(overall.map_or(b, |a| join(a, b)));
        }
        if shapes.len() < Self::MIN_SHAPES {
            return Self {
                bounds,
                min_x: 0.0,
                min_y: 0.0,
                inv_w: 0.0,
                inv_h: 0.0,
                cols: 0,
                rows: 0,
                cells: Vec::new(),
                large: Vec::new(),
            };
        }
        let [min_x, min_y, max_x, max_y] = overall.unwrap_or([0.0; 4]);
        let width = (max_x - min_x).max(1.0);
        let height = (max_y - min_y).max(1.0);
        let cols = Self::GRID_SIDE;
        let rows = Self::GRID_SIDE;
        let inv_w = cols as f32 / width;
        let inv_h = rows as f32 / height;
        let mut cells = vec![Vec::new(); cols * rows];
        let mut large = Vec::new();
        for (i, b) in bounds.iter().enumerate() {
            let x0 =
                (((b[0] - min_x) * inv_w).floor() as isize).clamp(0, cols as isize - 1) as usize;
            let x1 =
                (((b[2] - min_x) * inv_w).floor() as isize).clamp(0, cols as isize - 1) as usize;
            let y0 =
                (((b[1] - min_y) * inv_h).floor() as isize).clamp(0, rows as isize - 1) as usize;
            let y1 =
                (((b[3] - min_y) * inv_h).floor() as isize).clamp(0, rows as isize - 1) as usize;
            // Where something has no place, its end can be before its beginning.
            let is_odd = x1 < x0 || y1 < y0;
            if is_odd || (x1 - x0 + 1) * (y1 - y0 + 1) > Self::MAX_CELLS_PER_SHAPE {
                large.push(i);
            } else {
                for y in y0..=y1 {
                    let row = y * cols;
                    for x in x0..=x1 {
                        cells[row + x].push(i);
                    }
                }
            }
        }
        Self {
            bounds,
            min_x,
            min_y,
            inv_w,
            inv_h,
            cols,
            rows,
            cells,
            large,
        }
    }

    fn candidates(&self, at: Point, reach: f32, out: &mut Vec<usize>) {
        out.clear();
        if self.cols == 0 {
            out.extend((0..self.bounds.len()).rev());
            return;
        }
        let x0 = (((at[0] - reach - self.min_x) * self.inv_w).floor() as isize)
            .clamp(0, self.cols as isize - 1) as usize;
        let x1 = (((at[0] + reach - self.min_x) * self.inv_w).floor() as isize)
            .clamp(0, self.cols as isize - 1) as usize;
        let y0 = (((at[1] - reach - self.min_y) * self.inv_h).floor() as isize)
            .clamp(0, self.rows as isize - 1) as usize;
        let y1 = (((at[1] + reach - self.min_y) * self.inv_h).floor() as isize)
            .clamp(0, self.rows as isize - 1) as usize;
        for y in y0..=y1 {
            let row = y * self.cols;
            for x in x0..=x1 {
                out.extend_from_slice(&self.cells[row + x]);
            }
        }
        out.extend_from_slice(&self.large);
        out.sort_unstable_by(|a, b| b.cmp(a));
        out.dedup();
    }
}

impl HitIndex {
    /// Builds a spatial hit grid and per-object bounding boxes for `scene` in a single pass.
    pub fn build(scene: &Scene) -> Self {
        let mut max_object: Option<u32> = None;
        for layer in &scene.layers {
            for shape in &layer.shapes {
                if shape.object != NO_OBJECT {
                    max_object = Some(max_object.map_or(shape.object, |m| m.max(shape.object)));
                }
            }
        }
        for picture in &scene.pictures {
            if picture.object != NO_OBJECT {
                max_object = Some(max_object.map_or(picture.object, |m| m.max(picture.object)));
            }
        }
        let mut object_bounds = vec![None; max_object.map_or(0, |m| m as usize + 1)];
        let mut layers = Vec::with_capacity(scene.layers.len());
        for layer in &scene.layers {
            let grid = LayerGrid::build(&layer.shapes);
            for (shape, &b) in layer.shapes.iter().zip(&grid.bounds) {
                if shape.object != NO_OBJECT {
                    let slot = &mut object_bounds[shape.object as usize];
                    *slot = Some(slot.map_or(b, |a| join(a, b)));
                }
            }
            layers.push(grid);
        }
        for picture in &scene.pictures {
            if picture.object != NO_OBJECT {
                let slot = &mut object_bounds[picture.object as usize];
                *slot = Some(slot.map_or(picture.bounds, |a| join(a, picture.bounds)));
            }
        }
        Self {
            layers,
            object_bounds,
        }
    }

    /// Precomputed bounding box for a single object id, if it has any drawn shapes or pictures.
    pub fn object_bounds(&self, object: u32) -> Option<[f32; 4]> {
        self.object_bounds.get(object as usize).copied().flatten()
    }

    /// Indexed equivalent of [`Scene::hit`], returning the exact same objects in topmost-first order.
    pub fn hit(
        &self,
        scene: &Scene,
        at: Point,
        reach: f32,
        visible: impl Fn(usize) -> bool,
    ) -> Vec<Hit> {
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
        for picture in scene
            .pictures
            .iter()
            .filter(|p| p.before == scene.layers.len())
        {
            if near(picture.bounds) {
                add(picture.object, scene.layers.len().saturating_sub(1));
            }
        }
        let mut candidates = Vec::new();
        for (index, (layer, grid)) in scene.layers.iter().zip(&self.layers).enumerate().rev() {
            if visible(index) {
                grid.candidates(at, reach, &mut candidates);
                for &i in &candidates {
                    if near(grid.bounds[i]) && layer.shapes[i].distance(at) <= reach {
                        add(layer.shapes[i].object, index);
                    }
                }
            }
            for picture in scene.pictures.iter().filter(|p| p.before == index) {
                if near(picture.bounds) {
                    add(picture.object, index);
                }
            }
        }
        found
    }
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

    /// Objects that a line touches.
    pub fn on_line(&self, from: Point, to: Point, visible: impl Fn(usize) -> bool) -> Vec<u32> {
        let touches = |outline: &[Point]| {
            contains(outline, from) || edges(outline).any(|(a, b)| cross(a, b, from, to))
        };
        let around = join(
            [from[0], from[1], from[0], from[1]],
            [to[0], to[1], to[0], to[1]],
        );
        let is_near = |bounds| overlap(bounds, around);
        let found = self.each(visible, |bounds, outline| {
            is_near(bounds) && touches(&outline())
        });
        let touched = found.into_iter().filter(|(_, (any, _))| *any);
        touched.map(|(object, _)| object).collect()
    }

    /// Whether objects are inside a line that goes around them, for all that are visible. An object is
    /// inside if all of its shapes are.
    pub fn in_lasso(
        &self,
        lasso: &[Point],
        visible: impl Fn(usize) -> bool,
    ) -> BTreeMap<u32, bool> {
        let ends = lasso.iter().map(|p| [p[0], p[1], p[0], p[1]]);
        let around = ends.reduce(join).unwrap_or([0.0; 4]);
        let sides: Vec<_> = edges(lasso).collect();
        let found = self.each(visible, |bounds: [f32; 4], outline| {
            let may_be = bounds[0] >= around[0]
                && bounds[1] >= around[1]
                && bounds[2] <= around[2]
                && bounds[3] <= around[3];
            if !may_be || lasso.len() < 3 {
                return false;
            }
            let outline = outline();
            let near = sides.iter().filter(|(a, b)| {
                let side = join([a[0], a[1], a[0], a[1]], [b[0], b[1], b[0], b[1]]);
                overlap(side, bounds)
            });
            let mut crossing =
                near.flat_map(|(a, b)| edges(&outline).map(|(c, d)| cross(*a, *b, c, d)));
            contains(lasso, outline[0]) && !crossing.any(|c| c)
        });
        let whole = found.into_iter().map(|(object, (_, all))| (object, all));
        whole.collect()
    }

    /// For each object, whether something is true for any of its shapes, and for all.
    fn each(
        &self,
        visible: impl Fn(usize) -> bool,
        is: impl Fn([f32; 4], &dyn Fn() -> Vec<Point>) -> bool,
    ) -> BTreeMap<u32, (bool, bool)> {
        let mut found = BTreeMap::new();
        let mut add = |object: u32, is: bool| {
            let (any, all) = found.entry(object).or_insert((false, true));
            *any |= is;
            *all &= is;
        };
        let layers = self.layers.iter().enumerate().filter(|(i, _)| visible(*i));
        let shapes = layers.flat_map(|(_, layer)| &layer.shapes);
        for shape in shapes.filter(|s| s.object != NO_OBJECT) {
            add(shape.object, is(shape.bounds(), &|| Shape::outline(shape)));
        }
        for picture in &self.pictures {
            let [left, bottom, right, top] = picture.bounds;
            let corners = || vec![[left, bottom], [right, bottom], [right, top], [left, top]];
            add(picture.object, is(picture.bounds, &corners));
        }
        found
    }
}

fn join(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

/// The lines around a polygon.
fn edges(points: &[Point]) -> impl Iterator<Item = (Point, Point)> {
    let next = points.iter().cycle().skip(1);
    points.iter().zip(next).map(|(a, b)| (*a, *b))
}

/// Whether a point is inside a polygon. Where the polygon goes around twice, as when a lasso crosses
/// itself, counts as inside too.
fn contains(polygon: &[Point], at: Point) -> bool {
    let turns: i32 = edges(polygon)
        .map(|(a, b)| {
            let is_left = side(a, b, at) > 0.0;
            match (a[1] <= at[1], b[1] <= at[1]) {
                (true, false) if is_left => 1,
                (false, true) if !is_left => -1,
                _ => 0,
            }
        })
        .sum();
    turns != 0
}

/// More than 0 if `at` is on the left of the line from `a` to `b`.
fn side(a: Point, b: Point, at: Point) -> f64 {
    let [a, b, at] = [a, b, at].map(|p| p.map(f64::from));
    (b[0] - a[0]) * (at[1] - a[1]) - (at[0] - a[0]) * (b[1] - a[1])
}

/// Whether two lines cross, or one ends on the other.
fn cross(a: Point, b: Point, c: Point, d: Point) -> bool {
    let box_of = |a: Point, b: Point| join([a[0], a[1], a[0], a[1]], [b[0], b[1], b[0], b[1]]);
    overlap(box_of(a, b), box_of(c, d))
        && side(a, b, c) * side(a, b, d) <= 0.0
        && side(c, d, a) * side(c, d, b) <= 0.0
}

#[cfg(test)]
mod tests {
    use crate::{Layer, NO_OBJECT, Point, Scene, Shape};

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

    /// A round pad, a square at 45 degrees, and a triangle.
    fn figures() -> Scene {
        let square = Shape::rounded_box(
            [100.0, 0.0],
            [20.0, 20.0],
            std::f32::consts::FRAC_PI_4,
            0.0,
            [255; 4],
            2,
        );
        let triangle = Shape::triangle([[200.0, 0.0], [220.0, 0.0], [200.0, 20.0]], [255; 4], 3);
        Scene {
            layers: vec![Layer {
                id: 0,
                shapes: vec![Shape::disc([0.0, 0.0], 20.0, [255; 4], 1), square, triangle],
            }],
            ..Scene::default()
        }
    }

    #[test]
    fn lines_touch_shapes_and_not_only_their_boxes() {
        let on = |a: Point, b: Point| figures().on_line(a, b, |_| true);
        assert_eq!(on([-50.0, 0.0], [300.0, 0.0]), [1, 2, 3]);
        // Past the corner of the box around each, but not over it.
        assert!(on([5.0, 11.0], [11.0, 5.0]).is_empty());
        assert!(on([111.0, 6.0], [106.0, 11.0]).is_empty());
        assert!(on([212.0, 20.0], [220.0, 12.0]).is_empty());
        // Completely inside of one.
        assert_eq!(on([-1.0, 0.0], [1.0, 0.0]), [1]);
        assert!(
            figures()
                .on_line([-50.0, 0.0], [300.0, 0.0], |_| false)
                .is_empty()
        );
    }

    #[test]
    fn lassos_take_what_is_completely_inside() {
        let inside = |lasso: &[Point]| -> Vec<u32> {
            let found = figures().in_lasso(lasso, |_| true);
            assert_eq!(found.len(), 3);
            found
                .into_iter()
                .filter(|(_, is)| *is)
                .map(|(o, _)| o)
                .collect()
        };
        let around = [[-20.0, -20.0], [130.0, -20.0], [130.0, 20.0], [-20.0, 20.0]];
        assert_eq!(inside(&around), [1, 2]);
        // Just around the disc, where the corners of its box are outside.
        let circle: Vec<_> = (0..40)
            .map(|i| (i as f32 * std::f32::consts::TAU / 40.0).sin_cos())
            .map(|(s, c)| [c * 10.5, s * 10.5])
            .collect();
        assert_eq!(inside(&circle), [1]);
        // With a notch that reaches into the square, all of whose corners are inside.
        let notched = [
            [80.0, -20.0],
            [120.0, -20.0],
            [120.0, 20.0],
            [103.0, 20.0],
            [100.0, 0.0],
            [97.0, 20.0],
            [80.0, 20.0],
        ];
        assert!(inside(&notched).is_empty());
        // In the other direction, and across itself.
        let twice: Vec<_> = circle
            .iter()
            .rev()
            .chain(circle.iter().rev())
            .copied()
            .collect();
        assert_eq!(inside(&twice), [1]);
        assert!(inside(&circle[..2]).is_empty());
    }

    #[test]
    fn hit_index_matches_linear_scan_on_large_layers() {
        let mut shapes = Vec::new();
        for i in 0..400u32 {
            let x = (i % 20) as f32 * 50.0;
            let y = (i / 20) as f32 * 50.0;
            shapes.push(Shape::line([x, y], [x + 30.0, y + 10.0], 8.0, [255; 4], i));
        }
        // Also include a board-spanning track that goes into the large overflow list.
        shapes.push(Shape::line(
            [0.0, 0.0],
            [1000.0, 1000.0],
            12.0,
            [255; 4],
            999,
        ));
        let scene = Scene {
            layers: vec![Layer { id: 1, shapes }],
            ..Scene::default()
        };
        let index = crate::HitIndex::build(&scene);
        for k in 0..50 {
            let at = [(k * 37 % 980) as f32, (k * 53 % 980) as f32];
            assert_eq!(
                index.hit(&scene, at, 15.0, |_| true),
                scene.hit(at, 15.0, |_| true),
                "mismatch at {at:?}"
            );
        }
        assert_eq!(index.object_bounds(999), scene.bounds_of(|o| o == 999));
    }
}
