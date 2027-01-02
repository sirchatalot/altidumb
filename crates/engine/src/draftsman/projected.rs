//! Views that are more than the board from one side: pictures of it at an angle, details of other views, single
//! components, the regions of a board, and how vias are made.

use std::sync::Arc;

use altium_io::xml::Element;

use super::canvas::{Filling, Placement, Stroke, around};
use super::draw::{Drawer, ViewPlace, kind_of, named_scale, quarters_of, scale_of};
use super::facts::{Edge, Projection, projections, ring_of};
use super::notes::{along, unit};
use super::styles::BLACK;
use super::tables::pattern;
use super::values::{At, color, number, point, text, whole};
use super::views::{Side, around_middle, edges, placing};

/// How far the line goes on next to the letter of a detail, before the scale of the view that it is in.
const SHELF: f64 = 20.0;
/// Under which name a document has each kind of protected via, in the words of IPC-4761.
const VIA_TYPES: [&str; 13] = [
    "None", "Type 1A", "Type 1B", "Type 2A", "Type 2B", "Type 3A", "Type 3B", "Type 4A", "Type 4B",
    "Type 5", "Type 6A", "Type 6B", "Type 7",
];

/// What a detail view shows of another view.
struct Detail<'a> {
    source: &'a Element<'static>,
    /// Around what, in positions on the board, and how far to each side.
    center: At,
    reach: At,
    is_round: bool,
}

impl Detail<'_> {
    /// Its edge on the paper.
    fn ring(&self, middle: At, scale: f64) -> Vec<At> {
        let [w, h] = self.reach.map(|v| v * scale);
        if self.is_round {
            let mut ring = super::facts::arc(middle, w, 0.0, 360.0);
            ring.pop();
            return ring;
        }
        ring_of(&(middle, [2.0 * w, 2.0 * h], [1.0, 0.0], 0.0))
    }
}

/// The lines that look from a side, if the document has them. Its own are newer than those in a view.
fn seen<'a>(
    all: impl Iterator<Item = &'a Projection>,
    side: &str,
    part: &str,
) -> Option<&'a Projection> {
    let mut all = all.filter(|p| p.side == side && p.designator == part);
    all.next()
}

impl<'a> Drawer<'a> {
    /// The lines that Altium calculated for a view, with their bounds.
    pub fn projected(&self, item: &Element<'static>, part: &str) -> Option<Projection> {
        let side = text(item, "ViewSide");
        let own = item.at("ProjectionInformation").map(projections);
        let own = own.unwrap_or_default();
        seen(own.iter(), &side, part)
            .or_else(|| seen(self.shared.facts.projections.iter(), &side, part))
            .cloned()
    }

    fn detail(&self, item: &Element<'static>) -> Option<Detail<'a>> {
        let id = whole(item, "SourceViewId")?;
        let source = self.items.iter().find(|i| whole(i, "Id") == Some(id))?;
        // A detail of a detail would have to end somewhere.
        if kind_of(source) == "BoardDetailViewData" {
            return None;
        }
        let radius = number(item, "SourceAreaRadius").filter(|r| *r > 0.0)?;
        let is_round = whole(item, "Shape") != Some(1);
        let reach = if is_round {
            [radius; 2]
        } else {
            point(item, "RectVector")
                .map(|v| v.map(f64::abs))
                .filter(|[x, y]| *x > 0.0 && *y > 0.0)
                .unwrap_or([radius; 2])
        };
        Some(Detail {
            source,
            center: point(item, "SourceAreaCenter")?,
            reach,
            is_round,
        })
    }

    /// The view that a detail is from.
    pub fn detail_of(&self, item: &Element<'static>) -> Option<&'a Element<'static>> {
        Some(self.detail(item)?.source)
    }

    /// Where the mark around what a detail shows is: the view that it is in, its middle, and a point of its edge.
    pub fn detail_source(&self, item: &Element<'static>) -> Option<(ViewPlace, [At; 2])> {
        let detail = self.detail(item)?;
        let source = self.view_place(detail.source)?;
        let middle = source.place.apply(detail.center);
        let [w, h] = detail.reach.map(|v| v * source.scale);
        let edge = [
            middle[0] + w,
            middle[1] + if detail.is_round { 0.0 } else { h },
        ];
        Some((source, [middle, edge]))
    }

    /// Where a view is that `view_place` leaves to this file.
    pub fn special_place(&self, item: &Element<'static>) -> Option<ViewPlace> {
        let at = point(item, "Location").unwrap_or_default();
        let scale = scale_of(item, "Scale");
        let turn = quarters_of(item) as f64 * 90.0;
        let put = |loose: Placement, space: [f64; 4]| {
            let place = loose.then(around_middle(loose, space, at, scale));
            ViewPlace {
                place,
                scale,
                area: place.bounds(space),
            }
        };
        let plain = Placement::scaled(scale, scale).then(Placement::turned(turn));
        match kind_of(item) {
            "BoardProjectionViewData" => Some(put(plain, self.projected(item, "")?.area)),
            "BoardDetailViewData" => {
                let detail = self.detail(item)?;
                let source = self.view_place(detail.source)?;
                let larger = scale / source.scale;
                let loose = source.place.then(Placement::scaled(larger, larger));
                let loose = loose.then(Placement::turned(turn));
                let [w, h] = detail.reach.map(|v| v * scale);
                let middle = loose.apply(detail.center);
                let moved = [at[0] + w - middle[0], at[1] + h - middle[1]];
                Some(ViewPlace {
                    place: loose.then(Placement::moved(moved)),
                    scale,
                    area: [at[0], at[1], at[0] + 2.0 * w, at[1] + 2.0 * h],
                })
            }
            "ComponentViewData" => {
                let name = text(item, "ComponentDesignator");
                if let Some(seen) = self.projected(item, &name) {
                    return Some(put(plain, seen.area));
                }
                let (kind, part) = self.part(&name)?;
                let side = Side::of(&text(item, "ViewSide"));
                let space = if side.is_flat() {
                    let edges = edges(kind, "");
                    let points = edges.iter().flat_map(|c| c.points.iter().copied());
                    let place = placing(part);
                    around(points.map(|p| place.apply(p)))?
                } else {
                    let look = part.look(side.place());
                    around(look.contours.iter().flat_map(|c| c.points.iter().copied()))?
                };
                let mirror = if side.is_mirrored() { -scale } else { scale };
                let loose = Placement::scaled(mirror, scale).then(Placement::turned(turn));
                Some(put(loose, space))
            }
            "BoardRegionViewData" => {
                let facts = &self.shared.facts;
                Some(put(plain, around(facts.outline.iter().copied())?))
            }
            _ => None,
        }
    }

    /// Draws the lines of a view that was calculated.
    fn edges(&mut self, lines: &[Edge], stroke: &Stroke) {
        for line in lines {
            self.canvas.line(line, stroke);
        }
    }

    fn side_and_scale(&self, item: &Element<'static>, scale: f64) -> [(&'static str, String); 2] {
        let side = text(item, "ViewSide");
        let side = side.strip_prefix("ISO").unwrap_or(&side).to_owned();
        [("ViewSide", side), ("ViewScale", named_scale(scale))]
    }

    /// The board with its parts, seen from above one of its corners.
    pub fn isometric_view(&mut self, item: &Element<'static>) {
        let (Some(view), Some(seen)) = (self.start(item), self.projected(item, "")) else {
            self.unknown(item, "use Tools » Import Changes to calculate it");
            return;
        };
        let line = self.shared.styles.line(item, "BoardShapeLineStyleId");
        self.edges(&seen.lines, &line);
        self.title(item, view.area, &self.side_and_scale(item, view.scale));
    }

    /// One component and nothing around it.
    pub fn component_view(&mut self, item: &Element<'static>) {
        let name = text(item, "ComponentDesignator");
        let Some(view) = self.start(item) else {
            self.unknown(item, "not in this file");
            return;
        };
        let line = self.shared.styles.line(item, "ComponentLineStyleId");
        if let Some(seen) = self.projected(item, &name) {
            self.edges(&seen.lines, &line);
        } else if let Some((kind, part)) = self.part(&name) {
            let side = Side::of(&text(item, "ViewSide"));
            if side.is_flat() {
                self.canvas.place = placing(part).then(view.place);
                for contour in &edges(kind, "") {
                    self.contour(contour, &line);
                }
                self.edges(&kind.details, &line);
            } else {
                let look = part.look(side.place());
                for contour in &look.contours {
                    self.contour(contour, &line);
                }
                self.edges(&look.details, &line);
            }
        }
        let scale = self.side_and_scale(item, view.scale);
        let [side, scale] = scale;
        let special = [side, scale, ("ComponentDesignator", name)];
        self.title(item, view.area, &special);
    }

    /// A picture that looks real. Files have those that Altium made.
    pub fn realistic_view(&mut self, item: &Element<'static>) {
        let at = point(item, "Location").unwrap_or_default();
        let size = ["Width", "Height"].map(|n| number(item, n).filter(|v| *v > 1.0));
        let [Some(w), Some(h)] = size else {
            return;
        };
        let space = [at[0], at[1], at[0] + w, at[1] + h];
        let side = whole(item, "Settings/ViewSideDataV2").unwrap_or(0);
        let [variant, own] = ["Variant", "Bitmap"].map(|n| text(item, &format!("Settings/{n}")));
        let photos = self.shared.facts.photos.iter().filter(|p| p.side == side);
        // The largest of the same variant, or else of any.
        let found = photos.max_by_key(|p| (p.variant == variant, p.width));
        let data =
            super::draw::picture(&own).or_else(|| Some(Arc::unwrap_or_clone(found?.data.clone())));
        // Something to click on.
        self.canvas
            .rectangle(space, Filling::Solid([255, 255, 255, 1]));
        match data {
            Some(data) => self.canvas.picture(space, 0, data),
            None if matches!(side, 0 | 1) => self.board_in_colors(space, side == 1),
            None => {
                self.unknown(item, "not in this file");
                return;
            }
        }
        let side = match side {
            0 => "Top",
            1 => "Bottom",
            _ => "Custom",
        };
        self.title(item, space, &[("ViewSide", side.to_owned())]);
    }

    /// The board as it is made, flat, for when there is no picture of it.
    fn board_in_colors(&mut self, [l, b, r, t]: [f64; 4], is_bottom: bool) {
        const MASK: [u8; 4] = [22, 98, 54, 255];
        const COVERED: [u8; 4] = [38, 128, 74, 255];
        const BARE: [u8; 4] = [212, 178, 92, 255];
        const INK: [u8; 4] = [245, 245, 245, 255];
        const BODY: [u8; 4] = [72, 74, 78, 255];
        const EDGE: [u8; 4] = [30, 31, 33, 255];
        let facts = &self.shared.facts;
        let area = facts.area;
        let scale = ((r - l) / (area[2] - area[0])).min((t - b) / (area[3] - area[1]));
        if !(scale.is_finite() && scale > 0.0) {
            return;
        }
        let loose = Placement::scaled(if is_bottom { -scale } else { scale }, scale);
        let [left, low, right, high] = loose.bounds(area);
        let middle = [(l + r - left - right) / 2.0, (b + t - low - high) / 2.0];
        let place = loose.then(Placement::moved(middle));
        self.canvas.place = place;
        let mut rings = vec![facts.outline.clone()];
        rings.extend(facts.cutouts.iter().cloned());
        self.canvas.area(&rings, Filling::Solid(MASK));
        let last = i64::from(is_bottom);
        let things = |id: i64| {
            let art = facts.art.iter().find(move |a| a.id == id);
            art.into_iter().flat_map(|a| &a.things)
        };
        for thing in things(1 + 31 * last) {
            for (shapes, paint) in [(&thing.copper, COVERED), (&thing.gaps, MASK)] {
                shapes.iter().for_each(|shape| self.shape(shape, paint));
            }
        }
        for (id, paint) in [(37 + last, BARE), (33 + last, INK)] {
            for shape in things(id).flat_map(|t| &t.copper) {
                self.shape(shape, paint);
            }
        }
        let paper = color(&self.shared.options, "SheetColor").unwrap_or([255; 4]);
        for hole in &facts.holes {
            self.shape(&hole.shape, paper);
        }
        let stroke = Stroke {
            width: 0.3,
            color: EDGE,
            dash: Vec::new(),
        };
        for kind in &facts.kinds {
            for part in &kind.parts {
                if part.is_bottom != is_bottom || facts.left_out.contains(&part.designator) {
                    continue;
                }
                self.canvas.place = placing(part).then(place);
                for contour in kind.bodies.iter().filter(|c| c.width <= 0.0) {
                    let ring = std::slice::from_ref(&contour.points);
                    self.canvas.area(ring, Filling::Solid(BODY));
                    self.contour(contour, &stroke);
                }
                self.edges(&kind.details, &stroke);
            }
        }
        self.canvas.place = Placement::NONE;
    }

    /// The regions of a board, each filled as its stack of layers is.
    pub fn region_view(&mut self, item: &Element<'static>) {
        let Some(view) = self.start(item) else { return };
        let shared = self.shared;
        let edge = shared.styles.line(item, "BorderLineStyleId");
        let pairs = item.at("RegionFillStyleIds");
        let pairs: Vec<_> = pairs.into_iter().flat_map(Element::children).collect();
        for (stack, ring) in &shared.facts.regions {
            let own = pairs.iter().find(|p| text(p, "Key") == *stack);
            if let Some((filling, back)) = own.and_then(|p| shared.styles.fill(p, "Value")) {
                if let (Filling::Hatch { .. }, Some(back)) = (filling, back) {
                    self.canvas
                        .area(std::slice::from_ref(ring), Filling::Solid(back));
                }
                self.canvas.area(std::slice::from_ref(ring), filling);
            }
            self.canvas.ring(ring, &edge);
        }
        self.board_edge(&edge);
        self.title(item, view.area, &self.side_and_scale(item, view.scale));
    }

    /// Part of another view, larger, with a mark around that part where it comes from.
    pub fn detail_view(&mut self, item: &Element<'static>) {
        let (Some(detail), Some(view)) = (self.detail(item), self.special_place(item)) else {
            self.unknown(item, "not in this file");
            return;
        };
        let label = text(item, "Label");
        let [l, b, r, t] = view.area;
        let middle = [f64::midpoint(l, r), f64::midpoint(b, t)];
        let ring = detail.ring(middle, view.scale);
        let paper = color(&self.shared.options, "SheetColor").unwrap_or([255; 4]);
        self.canvas
            .area(std::slice::from_ref(&ring), Filling::Solid(paper));
        // The same view again at another place, without what is outside.
        let begun = self.canvas.mark();
        self.within = Some(view);
        self.item(detail.source);
        self.within = None;
        self.canvas.place = Placement::NONE;
        self.canvas.cut_since(begun, &ring);
        let edge = self.shared.styles.line(item, "DetailAreaBorderLineStyleId");
        self.canvas.ring(&ring, &edge);
        let special = [
            ("ViewLabel", label.clone()),
            ("ViewScale", named_scale(view.scale)),
        ];
        self.title(item, view.area, &special);
        self.detail_mark(item, &detail, &label);
    }

    fn detail_mark(&mut self, item: &Element<'static>, detail: &Detail, label: &str) {
        let Some(source) = self.view_place(detail.source) else {
            return;
        };
        let styles = &self.shared.styles;
        let middle = source.place.apply(detail.center);
        let edge = styles.line(item, "SourceAreaBorderLineStyleId");
        let ring = detail.ring(middle, source.scale);
        self.canvas.place = Placement::NONE;
        self.canvas.ring(&ring, &edge);
        let mut letters = styles.letters(item, "TitleFontStyleId", "UseDocumentFontForTitle", "");
        letters.color = edge.color;
        let way = point(item, "Leader").filter(|_| text(item, "DisplayMode") != "WithoutLeader");
        let Some((leader, way)) = way.and_then(|l| Some((l, unit(l)?))) else {
            let at = [middle[0], middle[1] - 0.36 * letters.size];
            self.write_at(label, &letters, at, 0.0);
            return;
        };
        let [w, h] = detail.reach.map(|v| v * source.scale);
        // From the edge in the direction of the middle.
        let far = if detail.is_round {
            w
        } else {
            (w / way[0].abs().max(1e-9)).min(h / way[1].abs().max(1e-9))
        };
        let from = along(middle, way, far);
        let elbow = [from[0] + leader[0], from[1] + leader[1]];
        let sign = if leader[0] < 0.0 { -1.0 } else { 1.0 };
        let end = [elbow[0] + sign * SHELF / source.scale, elbow[1]];
        let line = styles.line(item, "ConnectionLineStyleId");
        self.canvas.line(&[from, elbow, end], &line);
        let x = end[0] + sign * (letters.width(label) / 2.0 + 0.45 * letters.size);
        self.write_at(label, &letters, [x, end[1]], 0.0);
    }

    /// How vias of a kind are closed, as a cut through one of them.
    pub fn via_type_view(&mut self, item: &Element<'static>) {
        let facts = &self.shared.facts;
        let at = point(item, "Location").unwrap_or_default();
        let scale = scale_of(item, "Scale");
        let logic = self.shared.stack.as_ref();
        let edge = Stroke {
            width: 0.38,
            ..self.shared.styles.line(item, "LineStyleId")
        };
        let is_copper = |goal: &str| matches!(goal, "Signal" | "InternalPlane");
        let Some(first) = facts.stack.iter().position(|l| is_copper(&l.goal)) else {
            self.unknown(item, "not in this file");
            return;
        };
        let last = facts.stack.iter().rposition(|l| is_copper(&l.goal));
        let layers = &facts.stack[first..=last.unwrap_or(first)];
        let tall = |l: &super::facts::StackRow| (l.thickness * scale).max(0.5);
        let wall = tall(&layers[0]);
        let high: f64 = layers.iter().map(tall).sum();
        let wide = high + wall;
        let center = at[0] + wide / 2.0;
        let (pad, barrel) = (wide / 4.0, wide / 6.0);
        let paint = |layer| pattern(logic, layer).unwrap_or((Filling::Solid(BLACK), None));
        let canvas = &mut self.canvas;
        let fill = |canvas: &mut super::canvas::Canvas,
                    ring: Vec<At>,
                    (filling, back): (Filling, Option<scene::Color>)| {
            if let (Filling::Hatch { .. }, Some(back)) = (filling, back) {
                canvas.area(std::slice::from_ref(&ring), Filling::Solid(back));
            }
            canvas.area(std::slice::from_ref(&ring), filling);
            canvas.ring(&ring, &edge);
        };
        let boxed = |l: f64, b: f64, r: f64, t: f64| vec![[l, b], [r, b], [r, t], [l, t]];
        let top = at[1] + high;
        // Insulation first. Copper lies in what is next to it.
        let mut y = top;
        let mut places = Vec::new();
        for layer in layers {
            places.push((layer, y - tall(layer), y));
            y -= tall(layer);
        }
        let middle = top - high / 2.0;
        for (i, (layer, low, up)) in places.iter().enumerate() {
            if is_copper(&layer.goal) {
                continue;
            }
            let (mut low, mut up) = (*low, *up);
            let inner = |j: usize| j > 0 && j + 1 < places.len() && is_copper(&places[j].0.goal);
            if inner(i + 1) && places[i + 1].1 > middle {
                low = places[i + 1].1;
            }
            if i > 0 && inner(i - 1) && places[i - 1].2 <= middle {
                up = places[i - 1].2;
            }
            fill(canvas, boxed(at[0], low, at[0] + wide, up), paint(layer));
        }
        for (layer, low, up) in places.iter().filter(|p| is_copper(&p.0.goal)) {
            fill(
                canvas,
                boxed(center - pad, *low, center + pad, *up),
                paint(layer),
            );
        }
        let hole = barrel - wall;
        fill(
            canvas,
            boxed(center - hole, at[1], center + hole, top),
            (Filling::Solid([255; 4]), None),
        );
        for side in [-1.0, 1.0] {
            let [a, b] = [center + side * hole, center + side * barrel];
            fill(
                canvas,
                boxed(a.min(b), at[1], a.max(b), top),
                paint(&layers[0]),
            );
        }
        let kind = whole(item, "ViaType").unwrap_or(0).clamp(0, 12) as usize;
        let styles = &self.shared.styles;
        let own = |name: &str| styles.fill(item, name);
        // One side, or both. The other side is as good where the view asks for it.
        let is_double = matches!(kind, 2 | 4 | 6 | 8 | 9 | 11 | 12);
        let is_below = whole(item, "Side") == Some(1);
        let on = [!is_below || is_double, is_below || is_double];
        let plug = match kind {
            5..=8 => Some((0.35 * high, "PlugFillId")),
            9..=12 => Some((high, "HoleFillId")),
            _ => None,
        };
        if let Some((deep, style)) = plug {
            let style = own(style).unwrap_or((Filling::Solid([200, 200, 200, 255]), None));
            if deep >= high {
                fill(
                    canvas,
                    boxed(center - hole, at[1], center + hole, top),
                    style,
                );
            } else {
                if on[0] {
                    fill(
                        canvas,
                        boxed(center - hole, top - deep, center + hole, top),
                        style,
                    );
                }
                if on[1] {
                    fill(
                        canvas,
                        boxed(center - hole, at[1], center + hole, at[1] + deep),
                        style,
                    );
                }
            }
        }
        let mask = facts.stack.iter().find(|l| l.goal == "SolderMask");
        let covers = !matches!(kind, 0 | 5 | 6 | 9);
        let thick = mask.map_or(1.5, tall).max(1.0);
        if covers {
            let style = match kind {
                // Dry film and solder mask in turn, and copper at the end.
                12 => paint(&layers[0]),
                _ => mask
                    .map(paint)
                    .or(own("CoverFillId"))
                    .unwrap_or((Filling::Solid([0, 128, 0, 255]), None)),
            };
            for (side, base) in [(1.0, top), (-1.0, at[1])] {
                if !on[usize::from(side < 0.0)] {
                    continue;
                }
                let up = |v: f64| base + side * v;
                let bend = wall.min(pad / 4.0);
                let ring = vec![
                    [at[0], up(-wall)],
                    [center - pad - bend, up(-wall)],
                    [center - pad, up(0.0)],
                    [center + pad, up(0.0)],
                    [center + pad + bend, up(-wall)],
                    [at[0] + wide, up(-wall)],
                    [at[0] + wide, up(thick - wall)],
                    [center + pad + bend, up(thick - wall)],
                    [center + pad, up(thick)],
                    [center - pad, up(thick)],
                    [center - pad - bend, up(thick - wall)],
                    [at[0], up(thick - wall)],
                ];
                fill(canvas, ring, style);
            }
            if matches!(kind, 3 | 4 | 7 | 8 | 10 | 11) {
                // A second layer over the first.
                let style = own("CoverFillId").unwrap_or(style);
                for (side, base) in [(1.0, top + thick), (-1.0, at[1] - thick)] {
                    if on[usize::from(side < 0.0)] {
                        let (low, up) =
                            (base.min(base + side * thick), base.max(base + side * thick));
                        fill(canvas, boxed(center - pad, low, center + pad, up), style);
                    }
                }
            }
        }
        let area = [
            at[0],
            at[1],
            at[0] + wide,
            top + if covers { thick } else { 0.0 },
        ];
        let special = [
            ("ViaType", VIA_TYPES[kind].to_owned()),
            ("ViewScale", named_scale(scale)),
        ];
        self.title(item, area, &special);
    }

    pub fn part(&self, name: &str) -> Option<(&'a super::facts::PartKind, &'a super::facts::Part)> {
        let shared = self.shared;
        let all = shared.facts.kinds.iter();
        let mut all = all.flat_map(|k| k.parts.iter().map(move |p| (k, p)));
        all.find(|(_, p)| p.designator == name)
    }
}
