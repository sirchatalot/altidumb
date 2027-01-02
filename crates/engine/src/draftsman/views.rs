//! Views of the board: its parts, its copper and its holes, from any side.

use altium_io::xml::Element;
use scene::Color;

use super::canvas::{Align, Filling, LINE, Placement, Stroke, around};
use super::draw::{Drawer, ViewPlace, kind_of, named_scale, scale_of};
use super::facts::{Contour, Part, PartKind, Shape, ring_of};
use super::sections::layer_of;
use super::styles::BLACK;
use super::tables::{drill_groups, drill_symbol};
use super::values::{At, color, flag, number, point, text, whole};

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

    /// Whether what goes right on the board goes left on the paper.
    fn is_mirrored(self) -> bool {
        matches!(self, Self::Bottom | Self::Back | Self::Left)
    }
}

/// How the outline of a part is found if its view doesn't say: the first of these that it has.
fn edges(kind: &PartKind, source: &str) -> Vec<Contour> {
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
        "Silkscreen" => [&kind.silkscreen, &kind.bodies, &kind.assembly],
        "BoundingBox" => [&[], &[], &[]],
        _ => [&kind.bodies, &kind.assembly, &kind.silkscreen],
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

/// Where a component puts what belongs to it. What is on the bottom side is turned over from left to right first.
pub fn placing(part: &Part) -> Placement {
    let flip = Placement::scaled(if part.is_bottom { -1.0 } else { 1.0 }, 1.0);
    flip.then(Placement::turned(part.degrees))
        .then(Placement::moved(part.at))
}

/// Where a part is from the side. What is on the bottom hangs upside down below the board.
fn standing(part: &Part, along: f64, thickness: f64) -> Placement {
    if part.is_bottom {
        Placement::scaled(1.0, -1.0).then(Placement::moved([along, -thickness]))
    } else {
        Placement::moved([along, 0.0])
    }
}

impl Drawer<'_> {
    /// Where a view is on the paper. `None` for what isn't a view of the board.
    pub fn view_place(&self, item: &Element<'static>) -> Option<ViewPlace> {
        let facts = &self.shared.facts;
        let kind = kind_of(item);
        if !matches!(
            kind,
            "BoardAssemblyViewData" | "BoardFabricationViewData" | "DrillViewView"
        ) {
            return None;
        }
        let side = Side::of(&text(item, "ViewSide"));
        let [l, b, r, t] = facts.area;
        let [low, high] = facts.heights;
        let space = match side {
            Side::Top | Side::Bottom if kind == "BoardAssemblyViewData" => facts.area,
            Side::Top | Side::Bottom => around(facts.outline.iter().copied()).unwrap_or(facts.area),
            Side::Front | Side::Back => [l, low, r, high],
            Side::Left | Side::Right => [b, low, t, high],
        };
        let scale = scale_of(item, "Scale");
        let turn = whole(item, "RotationV2").map_or(0.0, |q| q.rem_euclid(4) as f64 * 90.0);
        let mirror = if side.is_mirrored() { -scale } else { scale };
        let loose = Placement::scaled(mirror, scale).then(Placement::turned(turn));
        let corner = loose.bounds(space);
        let at = point(item, "Location").unwrap_or_default();
        let place = loose.then(Placement::moved([at[0] - corner[0], at[1] - corner[1]]));
        Some(ViewPlace {
            place,
            scale,
            area: place.bounds(space),
        })
    }

    /// What dimensions can be tied to in a view, by what it belongs to: rings or open lines, as positions in the view.
    pub fn edges_of(&self, item: &Element<'static>) -> Vec<(String, Vec<At>, bool)> {
        let facts = &self.shared.facts;
        let side = Side::of(&text(item, "ViewSide"));
        let mut found = Vec::new();
        let is_assembly = kind_of(item) == "BoardAssemblyViewData";
        if matches!(side, Side::Top | Side::Bottom) {
            for ring in std::iter::once(&facts.outline).chain(&facts.cutouts) {
                found.push((super::new::OUTLINE.to_owned(), ring.clone(), true));
            }
            for hole in &facts.holes {
                found.push((super::new::OUTLINE.to_owned(), vec![hole.at], false));
            }
        } else {
            let [l, b, r, t] = facts.area;
            let (from, to) = if matches!(side, Side::Front | Side::Back) {
                (l, r)
            } else {
                (b, t)
            };
            let low = -facts.thickness;
            let ring = vec![[from, low], [to, low], [to, 0.0], [from, 0.0]];
            found.push(("BoardOutline".to_owned(), ring, true));
        }
        if !is_assembly {
            return found;
        }
        for kind in &facts.kinds {
            let above = edges(kind, "");
            for part in &kind.parts {
                let stand = |along: f64| standing(part, along, facts.thickness);
                let (contours, place) = match side {
                    Side::Top | Side::Bottom if part.is_bottom == (side == Side::Bottom) => {
                        (&above, placing(part))
                    }
                    Side::Top | Side::Bottom => continue,
                    Side::Front | Side::Back => (&part.front, stand(part.at[0])),
                    Side::Left | Side::Right => (&part.right, stand(part.at[1])),
                };
                for contour in contours {
                    let points = contour.points.iter().map(|p| place.apply(*p)).collect();
                    found.push((part.designator.clone(), points, contour.width <= 0.0));
                }
            }
        }
        found
    }

    fn start(&mut self, item: &Element<'static>) -> Option<ViewPlace> {
        let place = self.view_place(item)?;
        self.canvas.place = place.place;
        // Something to click on, where nothing is drawn.
        let [l, b, r, t] = place.area;
        self.canvas.place = Placement::NONE;
        self.canvas
            .rectangle([l, b, r, t], Filling::Solid([255, 255, 255, 1]));
        self.canvas.place = place.place;
        Some(place)
    }

    fn board_edge(&mut self, stroke: &Stroke) {
        let facts = &self.shared.facts;
        for ring in std::iter::once(&facts.outline).chain(&facts.cutouts) {
            self.canvas.ring(ring, stroke);
        }
    }

    fn shape(&mut self, shape: &Shape, paint: Color) {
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

    fn outlined(&mut self, shape: &Shape, stroke: &Stroke) {
        for ring in rings(shape) {
            self.canvas.ring(&ring, stroke);
        }
    }

    fn contour(&mut self, contour: &Contour, stroke: &Stroke) {
        if contour.width > 0.0 {
            self.canvas.line(&contour.points, stroke);
        } else {
            self.canvas.ring(&contour.points, stroke);
        }
    }

    pub fn assembly_view(&mut self, item: &Element<'static>) {
        let Some(view) = self.start(item) else { return };
        let shared = self.shared;
        let facts = &shared.facts;
        let side = Side::of(&text(item, "ViewSide"));
        let edge = shared.styles.line(item, "BoardShapeLineStyleId");
        let line = shared.styles.line(item, "ComponentLineStyleId");
        let is_flat = matches!(side, Side::Top | Side::Bottom);
        if is_flat {
            self.board_edge(&edge);
            let least = match text(item, "HoleDisplayMode").as_str() {
                "None" => f64::MAX,
                "All" => 0.0,
                _ => number(item, "MinimumHoleDiameter").unwrap_or(0.0),
            };
            for hole in facts.holes.iter().filter(|h| h.size >= least) {
                self.outlined(&hole.shape, &line);
            }
        } else {
            let [l, b, r, t] = facts.area;
            let (from, to) = if matches!(side, Side::Front | Side::Back) {
                (l, r)
            } else {
                (b, t)
            };
            self.canvas.frame([from, -facts.thickness, to, 0.0], &edge);
        }
        let settings = item
            .at("ComponentDisplaySettings")
            .into_iter()
            .flat_map(Element::children);
        let settings: Vec<_> = settings.collect();
        let usual = item.at("DefaultComponentDisplaySettings");
        let elements = item
            .at("ElementItems")
            .into_iter()
            .flat_map(Element::children);
        let elements: Vec<_> = elements.collect();
        let shows_left_out = text(&shared.options, "NonFittedComponentDisplayMode") != "Hide";
        for kind in &facts.kinds {
            for part in &kind.parts {
                let own = settings
                    .iter()
                    .find(|s| text(s, "ComponentDesignator") == part.designator);
                let own = own.copied().or(usual);
                let element = elements.iter().find(|e| {
                    kind_of(e) == "BoardComponentElementItemData"
                        && text(e, "Designator") == part.designator
                });
                let hidden = own.is_some_and(|s| text(s, "ShowComponent") == "false")
                    || element.is_some_and(|e| text(e, "IsShow") == "false");
                if hidden || (is_flat && part.is_bottom != (side == Side::Bottom)) {
                    continue;
                }
                let is_left_out = facts.left_out.contains(&part.designator);
                if is_left_out && !shows_left_out {
                    continue;
                }
                if !is_flat {
                    self.part_from_side(part, side, &view, &line);
                    continue;
                }
                let source = element.map(|e| text(e, "GeometrySource"));
                let source = source.or_else(|| own.map(|s| text(s, "ComponentGeometrySource")));
                self.part_from_above(
                    item,
                    kind,
                    part,
                    &source.unwrap_or_default(),
                    &view,
                    &line,
                    is_left_out,
                );
                let caption = element.and_then(|e| e.at("DesignatorData"));
                let is_named = match (caption, own) {
                    (Some(caption), _) => flag(caption, "IsShow"),
                    (None, Some(own)) => flag(own, "ShowDesignator"),
                    (None, None) => true,
                };
                if is_named {
                    self.caption(item, kind, part, caption, &view);
                }
            }
        }
        let special = [
            ("ViewSide", text(item, "ViewSide")),
            ("ViewScale", named_scale(view.scale)),
        ];
        self.title(item, view.area, &special);
    }

    fn part_from_side(&mut self, part: &Part, side: Side, view: &ViewPlace, line: &Stroke) {
        let (contours, along) = match side {
            Side::Front | Side::Back => (&part.front, part.at[0]),
            _ => (&part.right, part.at[1]),
        };
        self.canvas.place = standing(part, along, self.shared.facts.thickness).then(view.place);
        for contour in contours {
            self.contour(contour, line);
        }
        self.canvas.place = view.place;
    }

    #[allow(clippy::too_many_arguments)] // Only called from one place.
    fn part_from_above(
        &mut self,
        item: &Element<'static>,
        kind: &PartKind,
        part: &Part,
        source: &str,
        view: &ViewPlace,
        line: &Stroke,
        is_left_out: bool,
    ) {
        self.canvas.place = placing(part).then(view.place);
        let more = item.at("ViewComponentDisplaySettingsData");
        for pad in &kind.pads {
            let (shows, paint) = match pad.is_smd {
                true => ("ShowSmdPads", "SmdPadsColor"),
                false => ("ShowThroughHolePads", "ThroughHolePadsColor"),
            };
            if let Some(more) = more.filter(|m| flag(m, shows)) {
                self.shape(&pad.shape, color(more, paint).unwrap_or([0, 176, 240, 255]));
            }
        }
        let edges = edges(kind, source);
        for contour in &edges {
            self.contour(contour, line);
        }
        if is_left_out
            && let Some(space) = around(edges.iter().flat_map(|c| c.points.iter().copied()))
        {
            let filling = Filling::Hatch {
                angles: [45.0, 135.0],
                both: true,
                gap: 6.0,
                width: 0.5,
                color: line.color,
            };
            self.canvas.rectangle(space, filling);
        }
        // Altium's second mode shows the silkscreen without the parts.
        if flag(item, "ShowSilkScreen") || text(item, "SilkScreenDisplayMode") == "WithComponents" {
            let paint = color(item, "SilkScreenColor").unwrap_or(BLACK);
            for contour in &kind.silkscreen {
                let stroke = Stroke {
                    width: contour.width.max(0.2),
                    color: paint,
                    dash: Vec::new(),
                };
                self.canvas.copper(&contour.points, &stroke, true);
            }
        }
        self.canvas.place = view.place;
    }

    /// The designator in the middle of a part, along its longer side.
    fn caption(
        &mut self,
        item: &Element<'static>,
        kind: &PartKind,
        part: &Part,
        caption: Option<&Element<'static>>,
        view: &ViewPlace,
    ) {
        let points = edges(kind, "AssemblyDrawing")
            .into_iter()
            .flat_map(|c| c.points);
        let Some(space) = around(points) else { return };
        let [l, b, r, t] = placing(part).then(view.place).bounds(space);
        let (wide, high) = (r - l, t - b);
        let styles = &self.shared.styles;
        let set = item.at("ViewComponentDisplaySettingsData");
        let limit = |name: &str, usual: f64| set.and_then(|s| number(s, name)).unwrap_or(usual);
        let mut style = match caption {
            Some(caption) => styles.letters(caption, "FontStyle", "", "TextColor"),
            None => styles.letters(item, "TitleFontStyleId", "", "TitleColor"),
        };
        // Only the font is kept with a caption. Its size follows from the space.
        style.size = 100.0;
        let is_upright = high > wide * 1.2;
        let (long, short) = if is_upright {
            (high, wide)
        } else {
            (wide, high)
        };
        let fits = (long * 0.95 / style.width(&part.designator).max(1.0))
            .min(short / (100.0 * LINE))
            * 100.0;
        let [least, most] = [
            limit("MinAutoFitFontSize", 5.0),
            limit("MaxAutoFitFontSize", 12.0),
        ];
        style.size = fits.clamp(least, most.max(least));
        let (x, y) = (f64::midpoint(l, r), f64::midpoint(b, t));
        let down = 0.36 * style.size;
        let (at, turn) = if is_upright {
            ([x + down, y], 90.0)
        } else {
            ([x, y - down], 0.0)
        };
        self.canvas
            .letters(&part.designator, &style, at, turn, Align::Middle);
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
        for art in &shared.facts.art {
            let on = shown.iter().find(|l| whole(l, "V7LayerId") == Some(art.id));
            if on.is_none() && art.id != own {
                continue;
            }
            if name.is_empty() || art.id == own {
                name.clone_from(&art.name);
            }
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
        if !name.is_empty() {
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
