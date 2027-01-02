//! Views of the board with its parts.
//!
//! What lies on the board comes first, from the copper up: copper, pads, solder mask, paste and silkscreen. Then the
//! layers that were chosen by hand, the parts, and their names.

use altium_io::xml::Element;
use i_overlay::core::overlay_rule::OverlayRule;
use scene::Color;

use super::canvas::{Align, Filling, LINE, Stroke, around};
use super::draw::{Drawer, ViewPlace, kind_of, named_scale};
use super::facts::{Art, Drawn, Part, PartKind, Shape, ring_of};
use super::sections::VIEW_SETTINGS;
use super::styles::BLACK;
use super::values::{At, color, flag, number, text, whole};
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
        let is_flat = matches!(side, Side::Top | Side::Bottom);
        if is_flat {
            self.on_the_board(item, side, &view);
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
                let element = elements.iter().copied().find(|e| {
                    kind_of(e) == "BoardComponentElementItemData"
                        && text(e, "Designator") == part.designator
                });
                let hidden = own.is_some_and(|s| text(s, "ShowComponent") == "false")
                    || element.is_some_and(|e| text(e, "IsShow") == "false");
                if hidden || (is_flat && part.is_bottom != (side == Side::Bottom)) {
                    continue;
                }
                // From the side, Altium only draws what is fitted.
                let is_left_out = facts.left_out.contains(&part.designator);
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
                    self.part_from_side(part, side, &view, &line);
                    continue;
                }
                let source = element.map(|e| text(e, "GeometrySource"));
                let source = source.or_else(|| own.map(|s| text(s, "ComponentGeometrySource")));
                let source = source.unwrap_or_default();
                self.part_from_above(kind, part, &source, &view, &line, is_left_out);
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
        let space = around(edges.iter().flat_map(|c| c.points.iter().copied()));
        if let Some(space) = space.filter(|_| is_left_out) {
            self.left_out(space);
        }
        for contour in &edges {
            self.contour(contour, line);
        }
        self.canvas.place = view.place;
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
        let set = item.at(VIEW_SETTINGS);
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
}
