//! Views of the board with its parts.
//!
//! What lies on the board comes first, from the copper up: copper, pads, solder mask, paste and silkscreen. Then the
//! layers that were chosen by hand, the parts, and their names.

use altium_io::xml::Element;
use i_overlay::core::overlay_rule::OverlayRule;
use scene::Color;

use super::canvas::{Align, Filling, Stroke, around};
use super::draw::{Drawer, ViewPlace, kind_of, named_scale};
use super::facts::{Art, Contour, Drawn, Hole, Part, PartKind, Shape, ring_of};
use super::sections::VIEW_SETTINGS;
use super::styles::BLACK;
use super::values::{At, color, flag, number, point, text, whole};
use super::views::{Side, edges, placing, standing};
use crate::board::pour::{area_of, combined, merged};

const RED: Color = [255, 0, 0, 255];

/// The layers of one side, by their numbers in the file.
struct Layers {
    copper: i64,
    overlay: i64,
    paste: i64,
    mask: i64,
}

impl Layers {
    fn of(side: Side) -> Self {
        let (copper, last) = if side == Side::Bottom {
            (32, 1)
        } else {
            (1, 0)
        };
        Self {
            copper,
            overlay: 33 + last,
            paste: 35 + last,
            mask: 37 + last,
        }
    }
}

/// What of the silkscreen is shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Silkscreen {
    Nothing,
    All,
    /// Only what belongs to no component.
    Free,
}

impl Silkscreen {
    fn of(item: &Element) -> Self {
        // Files that don't say it have the older choice between all and nothing.
        match text(item, "SilkScreenDisplayMode").as_str() {
            "None" => Self::Nothing,
            "WithComponents" => Self::All,
            "" if flag(item, "ShowSilkScreen") => Self::All,
            "" => Self::Nothing,
            _ => Self::Free,
        }
    }
}

/// The edge of a shape, with lines as wide as they are. All rings go the same way around, and holes the other.
pub fn solid(shape: &Shape) -> Vec<Vec<At>> {
    let turned = |mut ring: Vec<At>, is_hole: bool| {
        if (area_of(&ring) < 0.0) != is_hole {
            ring.reverse();
        }
        ring
    };
    let mut found = Vec::new();
    for area in &shape.areas {
        let rings = area.iter().enumerate();
        found.extend(rings.map(|(i, ring)| turned(ring.clone(), i > 0)));
    }
    for line in &shape.lines {
        for pair in line.points.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let long = dx.hypot(dy);
            let along = if long > 0.0 {
                [dx / long, dy / long]
            } else {
                [1.0, 0.0]
            };
            let middle = [0, 1].map(|i| f64::midpoint(a[i], b[i]));
            let size = [long + line.width, line.width];
            found.push(turned(
                ring_of(&(middle, size, along, line.width / 2.0)),
                false,
            ));
        }
    }
    let boxes = shape.boxes.iter().map(|b| turned(ring_of(b), false));
    found.extend(boxes);
    found
}

/// The middle of a pad, if that is what it is.
fn middle_of(thing: &Drawn) -> Option<At> {
    let rings = thing.copper.iter().flat_map(solid).flatten();
    let [l, b, r, t] = around(rings)?;
    Some([f64::midpoint(l, r), f64::midpoint(b, t)])
}

impl Drawer<'_> {
    pub fn assembly_view(&mut self, item: &Element<'static>) {
        let Some(view) = self.start(item) else { return };
        let shared = self.shared;
        let facts = &shared.facts;
        let side = Side::of(&text(item, "ViewSide"));
        let edge = shared.styles.line(item, "BoardShapeLineStyleId");
        let line = shared.styles.line(item, "ComponentLineStyleId");
        let is_flat = side.is_flat();
        // From the side: how near something is, and what it is. Without a part, that is the board.
        let mut standing_up: Vec<(f64, Option<&Part>, [f64; 4], Stroke)> = Vec::new();
        if is_flat {
            self.on_the_board(item, side, &view);
            self.board_edge(&edge);
            let mode = text(item, "HoleDisplayMode");
            let least = number(item, "MinimumHoleDiameter").unwrap_or(0.0);
            let is_shown = |hole: &&Hole| match mode.as_str() {
                "ShowNone" => false,
                "ShowAll" => true,
                "ShowOnlyPads" => !hole.is_via,
                _ => hole.size >= least,
            };
            for hole in facts.holes.iter().filter(is_shown) {
                self.outlined(&hole.shape, &line);
            }
        } else if let Some(seen) = self.replacement(item) {
            for edge in &seen.lines {
                self.canvas.line(edge, &line);
            }
            let special = [
                ("ViewSide", text(item, "ViewSide")),
                ("ViewScale", named_scale(view.scale)),
            ];
            self.title(item, view.area, &special);
            return;
        } else {
            let [l, b, r, t] = facts.area;
            let (from, to) = if matches!(side, Side::Front | Side::Back) {
                (l, r)
            } else {
                (b, t)
            };
            let board = [from, -facts.thickness, to, 0.0];
            standing_up.push((side.nearest(facts.area_of_board()), None, board, edge));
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
        // A view can have a variant of its own.
        let own = text(item, &format!("{VIEW_SETTINGS}/Variant"));
        let left_out = if matches!(own.as_str(), "" | "Document") {
            facts.left_out.clone()
        } else {
            facts.without(&own)
        };
        for kind in &facts.kinds {
            for part in &kind.parts {
                let own = settings
                    .iter()
                    .find(|s| text(s, "ComponentDesignator") == part.designator);
                let own = own.copied().or(usual);
                let element = elements.iter().copied().find(|e| {
                    kind_of(e) == "BoardComponentElementItemData"
                        && text(e, "Designator") == part.designator
                });
                let hidden = own.is_some_and(|s| text(s, "ShowComponent") == "false")
                    || element.is_some_and(|e| text(e, "IsShow") == "false");
                let source = element.map(|e| text(e, "GeometrySource"));
                let source = source.or_else(|| own.map(|s| text(s, "ComponentGeometrySource")));
                let source = source.unwrap_or_default();
                let is_behind = is_flat && part.is_bottom != (side == Side::Bottom);
                // From the side, Altium only draws what is fitted.
                let is_left_out = left_out.contains(&part.designator);
                if is_behind && !hidden && !is_left_out {
                    self.behind(kind, part, &source, &view, &line);
                }
                if hidden || is_behind {
                    continue;
                }
                if is_left_out && !(shows_left_out && is_flat) {
                    continue;
                }
                // A part has the color of the line, unless it was given its own. That is black until then.
                let mut line = line.clone();
                let paint = element.or(own).and_then(|e| color(e, "Color"));
                if let Some(paint) = paint.filter(|p| *p != BLACK) {
                    line.color = paint;
                }
                if !is_flat {
                    let points = kind.bodies.iter().flat_map(|c| &c.points);
                    let space = around(points.copied()).unwrap_or([0.0; 4]);
                    let space = placing(part).bounds(space);
                    standing_up.push((side.nearest(space), Some(part), space, line));
                    continue;
                }
                self.part_from_above(kind, part, &source, &view, &line, is_left_out);
                let data = element.and_then(|e| e.at("DesignatorData"));
                let caption = match (data, own) {
                    (Some(data), _) => {
                        Caption::new(data, "IsShow", "Location", "FontStyle", "TextColor")
                    }
                    (None, Some(own)) => Caption::new(
                        own,
                        "ShowDesignator",
                        "DesignatorLocation",
                        "FontStyleId",
                        "DesignatorColor",
                    ),
                    (None, None) => Caption {
                        is_shown: true,
                        ..Caption::default()
                    },
                };
                if caption.is_shown {
                    self.caption(item, kind, part, &source, &caption, &view);
                }
            }
        }
        // What is nearer covers what is behind it.
        standing_up.sort_by(|a, b| a.0.total_cmp(&b.0));
        let paper = Filling::Solid(color(&shared.options, "SheetColor").unwrap_or([255; 4]));
        for (_, part, space, line) in &standing_up {
            if let Some(part) = part {
                self.part_from_side(part, side, &view, line, paper);
            } else {
                self.canvas.rectangle(*space, paper);
                self.canvas.frame(*space, line);
            }
        }
        let special = [
            ("ViewSide", text(item, "ViewSide")),
            ("ViewScale", named_scale(view.scale)),
        ];
        // Parts can stick out at the top. The title is where the board ends.
        let mut area = view.area;
        if is_flat {
            let board = around(facts.outline.iter().map(|p| view.place.apply(*p)));
            area[3] = board.map_or(area[3], |b| b[3]);
        }
        self.title(item, area, &special);
    }

    /// Draws things in one color. If one can see through it, they are made one area first, because the color would
    /// be stronger where two of them overlap.
    fn painted<'a>(&mut self, shapes: impl Iterator<Item = &'a Shape>, paint: Color) {
        match paint[3] {
            0 => {}
            255 => shapes.for_each(|shape| self.shape(shape, paint)),
            _ => {
                let rings: Vec<_> = shapes.flat_map(solid).collect();
                for area in merged(&rings) {
                    self.canvas.area(&area, Filling::Solid(paint));
                }
            }
        }
    }

    /// Everything flat on a side that the view shows, without the parts.
    fn on_the_board(&mut self, item: &Element<'static>, side: Side, view: &ViewPlace) {
        let facts = &self.shared.facts;
        let layers = Layers::of(side);
        let art = |id: i64| facts.art.iter().find(|a| a.id == id);
        if let Some(more) = item.at(VIEW_SETTINGS) {
            self.copper_of(more, side, art(layers.copper), view);
            if flag(more, "ShowMaska") {
                let paint = color(more, "MaskaColor").unwrap_or([128, 0, 128, 255]);
                self.mask(art(layers.mask), paint);
            }
            if flag(more, "ShowPasta") {
                let paint = color(more, "PastaColor").unwrap_or([128, 128, 128, 255]);
                let things = art(layers.paste).into_iter().flat_map(|a| &a.things);
                self.painted(things.flat_map(|t| &t.copper), paint);
            }
        }
        self.silkscreen(item, side, art(layers.overlay), view);
        // The first in the list is in front of the others.
        let shown = item
            .at("ShowedLayers")
            .into_iter()
            .flat_map(Element::children);
        let shown: Vec<_> = shown.filter(|l| flag(l, "Visible")).collect();
        for layer in shown.into_iter().rev() {
            let Some(art) = whole(layer, "V7LayerId").and_then(art) else {
                continue;
            };
            let paint = color(layer, "Color").unwrap_or(art.color);
            self.painted(art.things.iter().flat_map(|t| &t.copper), paint);
        }
    }

    /// The copper of a side and its pads, each in its color.
    fn copper_of(
        &mut self,
        more: &Element<'static>,
        side: Side,
        art: Option<&Art>,
        view: &ViewPlace,
    ) {
        let facts = &self.shared.facts;
        let things = || art.into_iter().flat_map(|a| &a.things);
        let has_all = flag(more, "ShowTopology");
        if has_all {
            let paint = color(more, "TopologyColor").unwrap_or(RED);
            self.painted(things().flat_map(|t| &t.copper), paint);
        }
        let mut has_pads = false;
        for (is_smd, shows, name, usual) in [
            (true, "ShowSmdPads", "SmdPadsColor", [0, 176, 240, 255]),
            (
                false,
                "ShowThroughHolePads",
                "ThroughHolePadsColor",
                [146, 208, 80, 255],
            ),
        ] {
            // The copper brings its pads along.
            if !has_all && !flag(more, shows) {
                continue;
            }
            has_pads = true;
            let paint = color(more, name).unwrap_or(usual);
            for kind in &facts.kinds {
                for part in &kind.parts {
                    let is_here = part.is_bottom == (side == Side::Bottom);
                    // Pads with holes are on both sides, but only known as they are on the side of their part.
                    if !is_here && is_smd {
                        continue;
                    }
                    self.canvas.place = placing(part).then(view.place);
                    let pads = kind.pads.iter().filter(|p| p.is_smd == is_smd);
                    self.painted(pads.map(|p| &p.shape), paint);
                }
            }
            self.canvas.place = view.place;
            let free = things().filter(|t| t.kind == "Pad" && !t.in_component);
            let free = free.filter(|t| {
                let Some(at) = middle_of(t) else { return false };
                let hole = facts.holes.iter().find(|h| {
                    let [x, y] = [0, 1].map(|i| h.at[i] - at[i]);
                    x.hypot(y) < 0.1
                });
                hole.map_or(is_smd, |h| !is_smd && !h.is_via)
            });
            self.painted(free.flat_map(|t| &t.copper), paint);
        }
        if !has_all && !has_pads {
            return;
        }
        let paper = color(&self.shared.options, "SheetColor").unwrap_or([255; 4]);
        for gap in things().flat_map(|t| &t.gaps) {
            self.shape(gap, paper);
        }
        for hole in facts.holes.iter().filter(|h| has_all || !h.is_via) {
            self.shape(&hole.shape, paper);
        }
    }

    /// Solder mask covers the whole board, except where the layer has something: those are its openings.
    fn mask(&mut self, art: Option<&Art>, paint: Color) {
        let facts = &self.shared.facts;
        let board = Shape {
            areas: vec![
                std::iter::once(&facts.outline)
                    .chain(&facts.cutouts)
                    .cloned()
                    .collect(),
            ],
            ..Shape::default()
        };
        let openings = art.into_iter().flat_map(|a| &a.things);
        let openings = openings
            .flat_map(|t| &t.copper)
            .chain(facts.holes.iter().filter(|h| !h.is_via).map(|h| &h.shape));
        let openings: Vec<_> = openings.flat_map(solid).collect();
        let left = combined(
            &merged(&solid(&board)),
            &merged(&openings),
            OverlayRule::Difference,
        );
        for area in left {
            self.canvas.area(&area, Filling::Solid(paint));
        }
    }

    fn silkscreen(
        &mut self,
        item: &Element<'static>,
        side: Side,
        art: Option<&Art>,
        view: &ViewPlace,
    ) {
        let shows = Silkscreen::of(item);
        if shows == Silkscreen::Nothing {
            return;
        }
        let paint = color(item, "SilkScreenColor").unwrap_or(BLACK);
        if let Some(art) = art.filter(|a| !a.things.is_empty()) {
            let things = art.things.iter();
            let things = things.filter(|t| shows == Silkscreen::All || !t.in_component);
            // Altium leaves out notes beside the board.
            let board = around(self.shared.facts.outline.iter().copied());
            let is_near = |t: &&Drawn| {
                let space = around(t.copper.iter().flat_map(solid).flatten());
                let (Some(board), Some(space)) = (board, space) else {
                    return true;
                };
                (0..2).all(|i| space[i] < board[i + 2] && board[i] < space[i + 2])
            };
            let things = things.filter(is_near);
            if paint[3] < 255 {
                self.painted(things.flat_map(|t| &t.copper), paint);
                return;
            }
            let paper = color(&self.shared.options, "SheetColor").unwrap_or([255; 4]);
            for thing in things {
                self.painted(thing.copper.iter(), paint);
                // Letters that are cut out of a box.
                self.painted(thing.gaps.iter(), paper);
            }
            return;
        }
        if shows == Silkscreen::Free {
            return;
        }
        // A drawing whose layers weren't stored still knows what belongs to its parts.
        for kind in &self.shared.facts.kinds {
            let here = |p: &&Part| p.is_bottom == (side == Side::Bottom);
            for part in kind.parts.iter().filter(here) {
                self.canvas.place = placing(part).then(view.place);
                for contour in &kind.silkscreen {
                    let stroke = Stroke {
                        width: contour.width.max(0.2),
                        color: paint,
                        dash: Vec::new(),
                    };
                    self.canvas.copper(&contour.points, &stroke, true);
                }
            }
        }
        self.canvas.place = view.place;
    }

    fn part_from_side(
        &mut self,
        part: &Part,
        side: Side,
        view: &ViewPlace,
        line: &Stroke,
        paper: Filling,
    ) {
        let along = match side {
            Side::Front | Side::Back => part.at[0],
            _ => part.at[1],
        };
        let look = part.look(side.place());
        self.canvas.place = standing(part, along, self.shared.facts.thickness).then(view.place);
        for contour in &look.contours {
            if contour.width <= 0.0 {
                self.canvas
                    .area(std::slice::from_ref(&contour.points), paper);
            }
            self.contour(contour, line);
        }
        for detail in &look.details {
            self.canvas.line(detail, line);
        }
        self.canvas.place = view.place;
    }

    fn part_from_above(
        &mut self,
        kind: &PartKind,
        part: &Part,
        source: &str,
        view: &ViewPlace,
        line: &Stroke,
        is_left_out: bool,
    ) {
        self.canvas.place = placing(part).then(view.place);
        let edges = edges(kind, source);
        // Lines within the outline of a body are only there with that outline.
        let has_details = edges == kind.bodies && source != "BodyProjectionSimple";
        let space = around(edges.iter().flat_map(|c| c.points.iter().copied()));
        if let Some(space) = space.filter(|_| is_left_out) {
            self.left_out(space);
        }
        let covers = kind.is_layered && edges == kind.bodies;
        let paper = Filling::Solid(color(&self.shared.options, "SheetColor").unwrap_or([255; 4]));
        for contour in &edges {
            if covers && contour.width <= 0.0 {
                self.canvas
                    .area(std::slice::from_ref(&contour.points), paper);
            }
            self.contour(contour, line);
        }
        for detail in kind.details.iter().filter(|_| has_details) {
            self.canvas.line(detail, line);
        }
        self.canvas.place = view.place;
    }

    /// Of a part on the other side, one sees what sticks out beyond the edge of the board.
    fn behind(
        &mut self,
        kind: &PartKind,
        part: &Part,
        source: &str,
        view: &ViewPlace,
        line: &Stroke,
    ) {
        let facts = &self.shared.facts;
        let place = placing(part);
        let mut edges = edges(kind, source);
        let is_bodies = edges == kind.bodies;
        if is_bodies && kind.is_layered {
            // What is largest is all there is to see.
            edges.sort_by(|a, b| {
                area_of(&b.points)
                    .abs()
                    .total_cmp(&area_of(&a.points).abs())
            });
            edges.truncate(1);
        }
        if is_bodies && source != "BodyProjectionSimple" {
            let lines = kind.details.iter().map(|d| Contour {
                points: d.to_vec(),
                width: line.width,
            });
            edges.extend(lines);
        }
        let points = || {
            edges
                .iter()
                .flat_map(|c| &c.points)
                .map(|p| place.apply(*p))
        };
        if points().all(|p| is_inside(p, &facts.outline)) {
            return;
        }
        self.canvas.place = view.place;
        for contour in &edges {
            let mut points: Vec<At> = contour.points.iter().map(|p| place.apply(*p)).collect();
            if contour.width <= 0.0 {
                points.extend(points.first().copied());
            }
            for pair in points.windows(2) {
                for piece in outside([pair[0], pair[1]], &facts.outline) {
                    self.canvas.line(&piece, line);
                }
            }
        }
    }

    /// Marks a part that isn't fitted, as the document wants it.
    fn left_out(&mut self, space: [f64; 4]) {
        let options = &self.shared.options;
        if text(options, "NonFittedComponentDisplayMode") == "Cross" {
            let [l, b, r, t] = space;
            let stroke = Stroke {
                width: 1.0,
                color: RED,
                dash: Vec::new(),
            };
            self.canvas.line(&[[l, b], [r, t]], &stroke);
            self.canvas.line(&[[l, t], [r, b]], &stroke);
            return;
        }
        self.fill(options, "NonFittedHatchingPatternStyleId", space);
    }

    /// The designator, where the view wants it.
    fn caption(
        &mut self,
        item: &Element<'static>,
        kind: &PartKind,
        part: &Part,
        source: &str,
        caption: &Caption,
        view: &ViewPlace,
    ) {
        let styles = &self.shared.styles;
        let mut style = match caption.source {
            Some((element, font, paint)) => styles.letters(element, font, "", paint),
            None => styles.letters(item, "TitleFontStyleId", "", "TitleColor"),
        };
        let set = item.at(VIEW_SETTINGS);
        let is_numbered = set.is_some_and(|s| text(s, "ComponentCaptionSource") == "BomItem");
        let words = if is_numbered {
            let mut rows = self.shared.facts.bom.iter().enumerate();
            let row = rows.find(|(_, r)| r.designators.contains(&part.designator));
            row.map_or(String::new(), |(i, row)| {
                row.number().map_or((i + 1).to_string(), str::to_owned)
            })
        } else {
            part.designator.clone()
        };
        let place = placing(part).then(view.place);
        let is_fitted = matches!(caption.place.as_str(), "" | "CenterFit");
        let source = if is_fitted { "AssemblyDrawing" } else { source };
        let points = edges(kind, source).into_iter().flat_map(|c| c.points);
        let Some(space) = around(points) else { return };
        let [l, b, r, t] = place.bounds(space);
        let (x, y) = (f64::midpoint(l, r), f64::midpoint(b, t));
        // Where the letters start, in a direction that isn't mirrored.
        let from = |place: super::canvas::Placement, at: At, turn: f64| {
            let (sin, cos) = turn.to_radians().sin_cos();
            let [from, to] = [at, [at[0] + cos, at[1] + sin]].map(|p| place.apply(p));
            (from, (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees())
        };
        let drawn = match caption.place.as_str() {
            "Silkscreen" => part.names[0],
            "AssemblyDrawing" => part.names[1],
            _ => None,
        };
        // In a detail, letters are larger by as much as everything else.
        let larger = view.scale / super::draw::scale_of(item, "Scale");
        style.size *= larger;
        let known = if caption.offset != [0.0; 2] {
            Some(from(place, caption.offset, caption.turn))
        } else if is_fitted {
            None
        } else if let Some((at, high, turn)) = drawn {
            style.size = high / 0.75 * larger;
            Some(from(view.place, at, turn))
        } else {
            // Along the longer side of the part, and seen in that direction from here on.
            let is_upright = caption.is_along && t - b > r - l;
            let [l, b, r, t] = if is_upright {
                [b, -r, t, -l]
            } else {
                [l, b, r, t]
            };
            let wide = style.width(&words);
            let (left, mid, right) = (l - wide, f64::midpoint(l, r) - wide / 2.0, r);
            let size = style.size;
            let high = t - 0.05 * size;
            let middle = f64::midpoint(b, t) - 0.6 * size;
            let low = b - 1.135 * size;
            let at = match caption.place.as_str() {
                "TopLeft" => [left, high],
                "Top" => [mid, high],
                "TopRight" => [right, high],
                "Left" => [left, middle],
                "Right" => [right, middle],
                "BottomLeft" => [left, low],
                "Bottom" => [mid, low],
                "BottomRight" => [right, low],
                _ => [mid, middle],
            };
            Some(if is_upright {
                ([-at[1], at[0]], 90.0)
            } else {
                (at, 0.0)
            })
        };
        if let Some((at, turn)) = known {
            // That is the corner of the line of text. The letters stand a bit above it.
            let (sin, cos) = turn.to_radians().sin_cos();
            let up = 0.245 * style.size;
            let at = [at[0] - sin * up, at[1] + cos * up];
            self.canvas.letters(&words, &style, at, turn, Align::Start);
            return;
        }
        let (wide, high) = (r - l, t - b);
        let limit =
            |name: &str, usual: f64| set.and_then(|s| number(s, name)).unwrap_or(usual) * larger;
        // Only the font is kept with a caption. Its size follows from the space.
        style.size = 100.0;
        let is_upright = high > wide * 1.2;
        let (long, short) = if is_upright {
            (high, wide)
        } else {
            (wide, high)
        };
        let fits = (long * 0.95 / style.width(&words).max(1.0)).min(short / style.line()) * 100.0;
        let [least, most] = [
            limit("MinAutoFitFontSize", 5.0),
            limit("MaxAutoFitFontSize", 12.0),
        ];
        style.size = fits.clamp(least, most.max(least));
        let down = 0.36 * style.size;
        let (at, turn) = if is_upright {
            ([x + down, y], 90.0)
        } else {
            ([x, y - down], 0.0)
        };
        self.canvas.letters(&words, &style, at, turn, Align::Middle);
    }
}

/// How a view names a part.
#[derive(Default)]
struct Caption<'a> {
    is_shown: bool,
    /// As files call it: `CenterFit`, `Silkscreen`, `Top` and the like.
    place: String,
    is_along: bool,
    /// Where the text starts, from the origin of the part, and how far it is turned on that.
    offset: At,
    turn: f64,
    /// What says which font and color it has, and under which names.
    source: Option<(&'a Element<'static>, &'static str, &'static str)>,
}

impl<'a> Caption<'a> {
    fn new(
        data: &'a Element<'static>,
        shown: &str,
        place: &str,
        font: &'static str,
        paint: &'static str,
    ) -> Self {
        Self {
            is_shown: flag(data, shown),
            place: text(data, place),
            is_along: text(data, "TextOrientation") == "AlongTheComponent",
            offset: point(data, "ManualOffset").unwrap_or_default(),
            turn: number(data, "ManualRotation").unwrap_or(0.0),
            source: Some((data, font, paint)),
        }
    }
}

/// Whether a point is inside of a ring.
fn is_inside([x, y]: At, ring: &[At]) -> bool {
    let next = ring.iter().cycle().skip(1);
    let crossed = ring.iter().zip(next).filter(|([ax, ay], [bx, by])| {
        (*ay > y) != (*by > y) && x < ax + (bx - ax) * (y - ay) / (by - ay)
    });
    crossed.count() % 2 == 1
}

/// The pieces of a line that are outside of a ring.
fn outside([from, to]: [At; 2], ring: &[At]) -> Vec<[At; 2]> {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let next = ring.iter().cycle().skip(1);
    let cuts = ring.iter().zip(next).filter_map(|(a, b)| {
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let turned = dx * ey - dy * ex;
        if turned.abs() < 1e-12 {
            return None;
        }
        let (px, py) = (a[0] - from[0], a[1] - from[1]);
        let along = (px * ey - py * ex) / turned;
        let on = (px * dy - py * dx) / turned;
        ((0.0..=1.0).contains(&along) && (0.0..=1.0).contains(&on)).then_some(along)
    });
    let mut cuts: Vec<f64> = cuts.chain([0.0, 1.0]).collect();
    cuts.sort_by(f64::total_cmp);
    let at = |part: f64| [from[0] + dx * part, from[1] + dy * part];
    let pieces = cuts.windows(2).filter(|pair| pair[1] - pair[0] > 1e-9);
    let pieces = pieces.filter(|pair| !is_inside(at(f64::midpoint(pair[0], pair[1])), ring));
    pieces.map(|pair| [at(pair[0]), at(pair[1])]).collect()
}
