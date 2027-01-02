//! Views of the board: where they are, its copper and its holes. `assembly.rs` has those with its parts.

use altium_io::xml::Element;
use scene::Color;

use super::canvas::{Filling, Placement, Stroke, around};
use super::draw::{Drawer, ViewPlace, kind_of, named_scale, quarters_of, scale_of};
use super::facts::{Contour, Curve, Part, PartKind, Projection, Shape, curves, ring_of};
use super::sections::layer_of;
use super::styles::BLACK;
use super::tables::{drill_groups, drill_symbol};
use super::values::{At, color, flag, point, text, whole};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
}

impl Side {
    pub fn of(name: &str) -> Self {
        match name {
            "Bottom" => Self::Bottom,
            "Front" => Self::Front,
            "Back" => Self::Back,
            "Left" => Self::Left,
            "Right" => Self::Right,
            _ => Self::Top,
        }
    }

    /// How far a view from the side is turned. They are unfolded around the view from the top, so the top side of the
    /// board is always next to that. Altium's PDF files show it for the front and the right. The others follow from it.
    fn unfolded(self) -> f64 {
        match self {
            Self::Top | Self::Bottom | Self::Front => 0.0,
            Self::Right => 90.0,
            Self::Back => 180.0,
            Self::Left => 270.0,
        }
    }

    /// From above or from below.
    pub fn is_flat(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }

    /// Which of [`Part::sides`] it is.
    pub fn place(self) -> usize {
        match self {
            Self::Right => 1,
            Self::Back => 2,
            Self::Left => 3,
            _ => 0,
        }
    }

    /// How near the nearest edge of something is to who looks from this side. More is nearer.
    pub fn nearest(self, [l, b, r, t]: [f64; 4]) -> f64 {
        match self {
            Self::Front => -b,
            Self::Right => r,
            Self::Left => -l,
            _ => t,
        }
    }

    /// Whether what goes right on the board goes left on the paper.
    pub fn is_mirrored(self) -> bool {
        matches!(self, Self::Bottom | Self::Back | Self::Left)
    }
}

/// How the outline of a part is found if its view doesn't say: the first of these that it has.
pub fn edges(kind: &PartKind, source: &str) -> Vec<Contour> {
    let boxed = || {
        let points = kind.pads.iter().flat_map(|p| rings(&p.shape)).flatten();
        let all = kind
            .silkscreen
            .iter()
            .flat_map(|c| c.points.iter().copied());
        let [l, b, r, t] = around(points.chain(all))?;
        Some(Contour {
            points: vec![[l, b], [r, b], [r, t], [l, t], [l, b]],
            width: 0.0,
        })
    };
    let order: [&[Contour]; 3] = match source {
        "AssemblyDrawing" => [&kind.assembly, &kind.bodies, &kind.silkscreen],
        "SilkScreen" | "Silkscreen" => [&kind.silkscreen, &kind.bodies, &kind.assembly],
        "BoundingBox" => [&[], &[], &[]],
        // As Altium documents its own choice. What is drawn for assembly only helps if there is nothing better.
        _ => [&kind.bodies, &kind.silkscreen, &kind.assembly],
    };
    let found = order
        .into_iter()
        .find(|c| !c.is_empty())
        .map(<[Contour]>::to_vec);
    found.or_else(|| Some(vec![boxed()?])).unwrap_or_default()
}

/// The rings around what a shape covers, with lines as thin as they are in the middle.
pub fn rings(shape: &Shape) -> Vec<Vec<At>> {
    let areas = shape.areas.iter().filter_map(|a| a.first().cloned());
    let lines = shape.lines.iter().map(|l| l.points.clone());
    areas
        .chain(lines)
        .chain(shape.boxes.iter().map(ring_of))
        .collect()
}

/// Where a component puts what belongs to it. What is on the bottom side is turned over from top to bottom first.
pub fn placing(part: &Part) -> Placement {
    let flip = Placement::scaled(1.0, if part.is_bottom { -1.0 } else { 1.0 });
    flip.then(Placement::turned(part.degrees))
        .then(Placement::moved(part.at))
}

/// Moves a view to its place. That is the lower left corner it would have if nobody had turned it around its middle.
pub fn around_middle(loose: Placement, [l, b, r, t]: [f64; 4], at: At, scale: f64) -> Placement {
    let middle = loose.apply([f64::midpoint(l, r), f64::midpoint(b, t)]);
    let half = [(r - l) * scale / 2.0, (t - b) * scale / 2.0];
    Placement::moved([at[0] + half[0] - middle[0], at[1] + half[1] - middle[1]])
}

/// Something in a view that an anchor can be tied to.
pub struct Target {
    /// What files call it.
    pub owner: String,
    /// What kind of thing that is, by number and by name.
    pub designation: (i64, &'static str),
    pub points: Vec<At>,
    pub is_closed: bool,
    pub curve: Option<Curve>,
}

impl Target {
    pub fn is_hole(&self) -> bool {
        self.designation.0 == 4
    }

    /// An anchor at its arc, for the view with a number and the point of the paper that was clicked.
    pub fn arc_anchor(&self, view: i64, at: At) -> Option<Element<'static>> {
        let curve = self.curve?;
        Some(super::new::snapped(
            self,
            &super::new::Part::Arc(curve),
            view,
            at,
        ))
    }
}

/// The place that the file has for a view which now fills an area: see [`around_middle`].
pub fn location_of(view: &ViewPlace, [l, b, r, t]: [f64; 4]) -> At {
    let [from, to] = [[0.0, 0.0], [1.0, 0.0]].map(|p| view.place.apply(p));
    let is_upright = (to[1] - from[1]).abs() > (to[0] - from[0]).abs();
    let (w, h) = if is_upright {
        (t - b, r - l)
    } else {
        (r - l, t - b)
    };
    [f64::midpoint(l, r) - w / 2.0, f64::midpoint(b, t) - h / 2.0]
}

/// Where a part is from the side. Its heights start at the side of the board that it is on, and always go up: what is on
/// the bottom has heights below zero.
pub fn standing(part: &Part, along: f64, thickness: f64) -> Placement {
    Placement::moved([along, if part.is_bottom { -thickness } else { 0.0 }])
}

impl<'a> Drawer<'a> {
    /// Where a view is on the paper. `None` for what isn't a view of the board.
    pub fn view_place(&self, item: &Element<'static>) -> Option<ViewPlace> {
        let facts = &self.shared.facts;
        let kind = kind_of(item);
        if !matches!(
            kind,
            "BoardAssemblyViewData" | "BoardFabricationViewData" | "DrillViewView"
        ) {
            return self.special_place(item);
        }
        let side = Side::of(&text(item, "ViewSide"));
        let [l, b, r, t] = facts.area;
        let [low, high] = facts.heights;
        let space = match side {
            Side::Top | Side::Bottom if kind == "BoardAssemblyViewData" => facts.area,
            Side::Top | Side::Bottom => facts.area_of_board(),
            Side::Front | Side::Back => [l, low, r, high],
            Side::Left | Side::Right => [b, low, t, high],
        };
        let scale = scale_of(item, "Scale");
        let turn = quarters_of(item) as f64 * 90.0;
        let turn = turn + side.unfolded();
        let seen = self.replacement(item);
        let space = seen.as_ref().map_or(space, |s| s.area);
        // Lines that were calculated are as one sees them.
        let is_mirrored = side.is_mirrored() && seen.is_none();
        let mirror = if is_mirrored { -scale } else { scale };
        let loose = Placement::scaled(mirror, scale).then(Placement::turned(turn));
        let at = point(item, "Location").unwrap_or_default();
        let place = loose.then(around_middle(loose, space, at, scale));
        Some(ViewPlace {
            place,
            scale,
            area: place.bounds(space),
        })
    }

    /// The calculated lines that a view from the side shows instead of outlines, if it wants them.
    pub fn replacement(&self, item: &Element<'static>) -> Option<Projection> {
        let side = Side::of(&text(item, "ViewSide"));
        if side.is_flat() || !flag(item, "UseProjection") {
            return None;
        }
        self.projected(item, "")
    }

    /// What dimensions and callouts can be tied to in a view, in the positions that the view has.
    pub fn targets_of(&self, item: &Element<'static>) -> Vec<Target> {
        let facts = &self.shared.facts;
        let mut found = Vec::new();
        let is_assembly = match kind_of(item) {
            "BoardAssemblyViewData" => true,
            "BoardFabricationViewData" | "DrillViewView" | "BoardRegionViewData" => false,
            // A detail has what the view has that it is from.
            "BoardDetailViewData" => {
                let source = self.detail_of(item);
                return source.map_or_else(Vec::new, |s| self.targets_of(s));
            }
            _ => return found,
        };
        let side = Side::of(&text(item, "ViewSide"));
        if side.is_flat() {
            let rings = std::iter::once((&facts.outline, (5, "Outline")))
                .chain(facts.cutouts.iter().map(|c| (c, (7, "Cutout"))));
            for (ring, designation) in rings {
                let owner = super::new::OUTLINE.to_owned();
                found.extend(curves(ring).into_iter().map(|curve| Target {
                    owner: owner.clone(),
                    designation,
                    points: Vec::new(),
                    is_closed: false,
                    curve: Some(curve),
                }));
                found.push(Target {
                    owner,
                    designation,
                    points: ring.clone(),
                    is_closed: true,
                    curve: None,
                });
            }
            for hole in &facts.holes {
                let radius = hole.size / 2.0;
                // Altium names holes by the quarter of a circle that they start with.
                let on = |degrees: f64| {
                    let (sin, cos) = degrees.to_radians().sin_cos();
                    [hole.at[0] + radius * cos, hole.at[1] + radius * sin]
                };
                let curve = Curve {
                    center: hole.at,
                    radius,
                    ends: [0.0, 45.0, 90.0].map(on),
                    range: [0; 2],
                };
                found.push(Target {
                    owner: format!("Hole: {}", hole.designator),
                    designation: (4, "Hole"),
                    points: vec![hole.at],
                    is_closed: false,
                    curve: (hole.kind == 0 && radius > 0.0).then_some(curve),
                });
            }
        } else {
            let [l, b, r, t] = facts.area_of_board();
            let (from, to) = if matches!(side, Side::Front | Side::Back) {
                (l, r)
            } else {
                (b, t)
            };
            let low = -facts.thickness;
            found.push(Target {
                owner: "BoardOutline".to_owned(),
                designation: (0, "None"),
                points: vec![[from, low], [to, low], [to, 0.0], [from, 0.0]],
                is_closed: true,
                curve: None,
            });
        }
        if !is_assembly {
            return found;
        }
        for (part, contours, place) in self.parts_in(side) {
            for contour in contours.iter() {
                found.push(Target {
                    owner: part.designator.clone(),
                    designation: (0, "None"),
                    points: contour.points.iter().map(|p| place.apply(*p)).collect(),
                    is_closed: contour.width <= 0.0,
                    curve: None,
                });
            }
        }
        found
    }

    /// The parts that one sees from a side, each with its outline there and how that is placed.
    fn parts_in(&self, side: Side) -> Vec<(&Part, Vec<Contour>, Placement)> {
        let facts = &self.shared.facts;
        let mut found = Vec::new();
        for kind in &facts.kinds {
            for part in &kind.parts {
                let stand = |along: f64| standing(part, along, facts.thickness);
                let (contours, place) = if side.is_flat() {
                    if part.is_bottom != (side == Side::Bottom) {
                        continue;
                    }
                    (edges(kind, ""), placing(part))
                } else {
                    let along = match side {
                        Side::Front | Side::Back => part.at[0],
                        _ => part.at[1],
                    };
                    let look = part.look(side.place());
                    (look.contours.clone(), stand(along))
                };
                found.push((part, contours, place));
            }
        }
        found
    }

    /// The views at a point of the paper, the one in front last.
    pub fn views_at(&self, at: At, reach: f64) -> Vec<(i64, ViewPlace, &'a Element<'static>)> {
        let all = self.items.iter().filter_map(|item| {
            let id = whole(item, "Id")?;
            let view = *self.views.get(&id)?;
            let [l, b, r, t] = view.area;
            let is_here = at[0] >= l - reach
                && at[0] <= r + reach
                && at[1] >= b - reach
                && at[1] <= t + reach;
            is_here.then_some((id, view, *item))
        });
        all.collect()
    }

    /// The smallest part at a point of the paper, in an assembly view.
    pub fn part_at(&self, at: At) -> Option<String> {
        let mut best: Option<(f64, String)> = None;
        for (_, view, item) in self.views_at(at, 0.0) {
            if kind_of(item) != "BoardAssemblyViewData" {
                continue;
            }
            let side = Side::of(&text(item, "ViewSide"));
            for (part, contours, place) in self.parts_in(side) {
                let place = place.then(view.place);
                let points = contours.iter().flat_map(|c| &c.points);
                let Some([l, b, r, t]) = around(points.map(|p| place.apply(*p))) else {
                    continue;
                };
                let is_in = (l..=r).contains(&at[0]) && (b..=t).contains(&at[1]);
                let size = (r - l) * (t - b);
                if is_in && best.as_ref().is_none_or(|(least, _)| size < *least) {
                    best = Some((size, part.designator.clone()));
                }
            }
        }
        best.map(|(_, name)| name)
    }

    pub fn size_of_part(&self, name: &str) -> Option<At> {
        let (kind, _) = self.part(name)?;
        let edges = edges(kind, "");
        let [l, b, r, t] = around(edges.iter().flat_map(|c| c.points.iter().copied()))?;
        Some([r - l, t - b])
    }

    pub fn start(&mut self, item: &Element<'static>) -> Option<ViewPlace> {
        let place = match self.within {
            Some(place) => place,
            None => self.view_place(item)?,
        };
        self.canvas.place = place.place;
        // Something to click on, where nothing is drawn.
        let [l, b, r, t] = place.area;
        self.canvas.place = Placement::NONE;
        self.canvas
            .rectangle([l, b, r, t], Filling::Solid([255, 255, 255, 1]));
        self.canvas.place = place.place;
        Some(place)
    }

    pub fn board_edge(&mut self, stroke: &Stroke) {
        let facts = &self.shared.facts;
        for ring in std::iter::once(&facts.outline).chain(&facts.cutouts) {
            self.canvas.ring(ring, stroke);
        }
    }

    pub fn shape(&mut self, shape: &Shape, paint: Color) {
        for area in &shape.areas {
            self.canvas.area(area, Filling::Solid(paint));
        }
        for line in &shape.lines {
            let stroke = Stroke {
                width: line.width,
                color: paint,
                dash: Vec::new(),
            };
            self.canvas.copper(&line.points, &stroke, true);
        }
        for uni in &shape.boxes {
            self.canvas.area(&[ring_of(uni)], Filling::Solid(paint));
        }
    }

    pub fn outlined(&mut self, shape: &Shape, stroke: &Stroke) {
        for ring in rings(shape) {
            self.canvas.ring(&ring, stroke);
        }
    }

    pub fn contour(&mut self, contour: &Contour, stroke: &Stroke) {
        if contour.width > 0.0 {
            self.canvas.line(&contour.points, stroke);
        } else {
            self.canvas.ring(&contour.points, stroke);
        }
    }

    pub fn fabrication_view(&mut self, item: &Element<'static>) {
        let Some(view) = self.start(item) else { return };
        let shared = self.shared;
        let shown = item
            .at("ShowedLayers")
            .into_iter()
            .flat_map(Element::children);
        let shown: Vec<_> = shown.filter(|l| flag(l, "Visible")).collect();
        let own = layer_of(item);
        let is_plain = text(item, "UseDefaultLayerColor") != "false";
        let usual = color(item, "DefaultLayerColor").unwrap_or(BLACK);
        let paper = color(&shared.options, "SheetColor").unwrap_or([255; 4]);
        let mut name = String::new();
        let mut has_holes = false;
        for art in &shared.facts.art {
            let on = shown.iter().find(|l| whole(l, "V7LayerId") == Some(art.id));
            if on.is_none() && art.id != own {
                continue;
            }
            if name.is_empty() || art.id == own {
                name.clone_from(&art.name);
            }
            has_holes |= art.is_copper;
            let paint = match on.and_then(|l| color(l, "Color")) {
                Some(paint) if !is_plain => paint,
                _ => usual,
            };
            for thing in &art.things {
                for shape in &thing.copper {
                    self.shape(shape, paint);
                }
                for gap in &thing.gaps {
                    self.shape(gap, paper);
                }
            }
        }
        // Notes and drawings on other layers go over holes.
        if has_holes {
            for hole in &shared.facts.holes {
                self.shape(&hole.shape, paper);
            }
        }
        self.board_edge(&shared.styles.line(item, "BoardShapeLineStyleId"));
        let special = [
            ("ViewLayerName", name),
            ("ViewSide", text(item, "ViewSide")),
            ("ViewScale", named_scale(view.scale)),
        ];
        self.title(item, view.area, &special);
    }

    pub fn drill_view(&mut self, item: &Element<'static>) {
        let Some(view) = self.start(item) else { return };
        let shared = self.shared;
        self.board_edge(&shared.styles.line(item, "BoardLineStyleId"));
        let logic = shared.drills.as_ref();
        let stroke = Stroke {
            width: 0.4,
            color: BLACK,
            dash: Vec::new(),
        };
        self.canvas.place = Placement::NONE;
        for group in drill_groups(&shared.facts, logic) {
            for hole in &group.holes {
                let at = view.place.apply(hole.at);
                drill_symbol(&mut self.canvas, group.symbol, at, group.size, &stroke);
            }
        }
        let special = [
            ("ViewSide", text(item, "ViewSide")),
            ("ViewScale", named_scale(view.scale)),
        ];
        self.title(item, view.area, &special);
    }
}
