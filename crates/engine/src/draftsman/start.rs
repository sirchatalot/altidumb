//! What new drawings of a board begin with.

use super::canvas::{MIL, around};
use super::draw::Drawer;
use super::{Facts, PAGES, Placement, Start, element};
use crate::edit::{Clipboard, Edit, Editor, FieldValue};
use crate::special::Scope;
use crate::{ItemKind, Motion, NewItem, Result};

/// The space on the sheet for drawings, in units of the paper: left, top and right, and where the title block begins.
const LEFT: f64 = 60.0;
const TOP: f64 = 1075.0;
const RIGHT: f64 = 1540.0;
const LOW: f64 = 110.0;
const APART: f64 = 40.0;

struct Layout<'a> {
    editor: &'a mut Editor,
    page: usize,
}

impl Layout<'_> {
    /// Places something with its upper left corner at a point, and returns its left, bottom, right and top.
    fn place(
        &mut self,
        kind: ItemKind,
        [left, top]: [f64; 2],
        fields: Vec<(String, FieldValue)>,
    ) -> Result<[f64; 4]> {
        let none = Clipboard::default();
        let item = NewItem {
            kind,
            points: vec![[0.0; 2]],
            motions: Vec::new(),
            fields,
        };
        let object = self
            .editor
            .apply(self.page, &Edit::Place { item }, &none)?
            .objects;
        let pages = self.editor.pages();
        let bounds = pages
            .get(self.page)
            .map(|p| crate::align::drawn(p, p.objects.len(), |o| Some(o as usize)));
        let bounds = bounds.and_then(|b| b.get(*object.first()? as usize).copied().flatten());
        let [l, b, r, t] = bounds.unwrap_or_default().map(|v| v / MIL);
        // Whole units, so that what is next to each other lines up.
        let by = [(left - l).round(), (top - t).round()];
        let motions = vec![Motion::Move {
            by: by.map(|v| v * MIL),
        }];
        let edit = Edit::Transform {
            objects: object,
            motions,
            keep: false,
            side: false,
        };
        self.editor.apply(self.page, &edit, &none)?;
        Ok([l + by[0], b + by[1], r + by[0], t + by[1]])
    }

    fn sheet(&mut self) -> Result<()> {
        self.page = self
            .editor
            .apply(self.page, &Edit::AddSheet, &Clipboard::default())?
            .page;
        Ok(())
    }

    fn set(&mut self, key: &str, value: FieldValue) -> Result<()> {
        let edit = Edit::Set {
            objects: Vec::new(),
            record: None,
            key: key.to_owned(),
            value,
        };
        self.editor.apply(self.page, &edit, &Clipboard::default())?;
        Ok(())
    }

    /// Where the first view of the page is.
    fn first_view(&self) -> Option<Placement> {
        let package = self.editor.package();
        let pages = element(package, PAGES)?;
        let shared = super::shared(package, None);
        let drawer = Drawer::new(&shared, pages.children().nth(self.page)?, Scope::default());
        drawer
            .items
            .iter()
            .find_map(|i| drawer.view_place(i))
            .map(|v| v.place)
    }

    /// How wide and how high the board is, measured between its outermost corners.
    fn sizes(&mut self, facts: &Facts) -> Result<()> {
        let Some([l, b, r, t]) = around(facts.outline.iter().copied()) else {
            return Ok(());
        };
        let Some(place) = self.first_view() else {
            return Ok(());
        };
        // The corner that is furthest in a direction, and the nearest to where the dimension goes among those.
        let corner = |far: &dyn Fn(&[f64; 2]) -> f64, near: &dyn Fn(&[f64; 2]) -> f64| {
            let all = facts.outline.iter().copied();
            all.min_by(|a, b| {
                (far(a), near(a))
                    .partial_cmp(&(far(b), near(b)))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        };
        let ends = [
            (
                corner(&|p| p[0], &|p| p[1]),
                corner(&|p| -p[0], &|p| p[1]),
                [f64::midpoint(l, r), b],
                [0.0, -30.0],
            ),
            (
                corner(&|p| p[1], &|p| p[0]),
                corner(&|p| -p[1], &|p| p[0]),
                [l, f64::midpoint(b, t)],
                [-30.0, 0.0],
            ),
        ];
        for (from, to, middle, out) in ends {
            let (Some(from), Some(to)) = (from, to) else {
                continue;
            };
            let middle = place.apply(middle);
            let points = [
                place.apply(from),
                place.apply(to),
                [middle[0] + out[0], middle[1] + out[1]],
            ];
            let item = NewItem {
                kind: ItemKind::LinearDimension,
                points: points.map(|p| p.map(|v| v * MIL)).to_vec(),
                motions: Vec::new(),
                fields: Vec::new(),
            };
            self.editor
                .apply(self.page, &Edit::Place { item }, &Clipboard::default())?;
        }
        Ok(())
    }
}

/// The largest usual scale at which the board fits into a space, as a field.
fn scale(facts: &Facts, space: [f64; 2]) -> (String, FieldValue) {
    let [l, b, r, t] = facts.area;
    let fits = |(a, d): &(i32, i32)| {
        let scale = f64::from(*a) / f64::from(*d);
        (r - l) * scale <= space[0] && (t - b) * scale <= space[1]
    };
    let scales = super::sections::SCALES;
    let found = scales.iter().position(fits).unwrap_or(scales.len() - 1);
    ("scale:".to_owned(), FieldValue::Choice(found as i32))
}

pub fn fill(editor: &mut Editor, start: Start, facts: &Facts) -> Result<()> {
    let mut layout = Layout { editor, page: 0 };
    match start {
        Start::Blank => {}
        Start::Fabrication => {
            layout.set(
                "parameter:Title",
                FieldValue::Text("Fabrication Drawing".to_owned()),
            )?;
            let own = scale(facts, [780.0, 560.0]);
            layout.set(&own.0, own.1.clone())?;
            let view = layout.place(ItemKind::DrillView, [LEFT + 45.0, TOP], vec![own])?;
            layout.sizes(facts)?;
            let legend = layout.place(
                ItemKind::LayerStackLegend,
                [(view[2] + APART).max(880.0), TOP],
                Vec::new(),
            )?;
            layout.place(
                ItemKind::DrillTable,
                [LEFT + 45.0, view[1] - 60.0],
                Vec::new(),
            )?;
            let words = [
                "If this drawing and the manufacturing files differ, follow the files.".to_owned(),
                format!(
                    "The finished board is {:.2} mm thick.",
                    facts.thickness / 96.0 * 25.4
                ),
            ];
            let mut fields = vec![("note:text:0".to_owned(), FieldValue::Text(words[0].clone()))];
            fields.push(("note:add".to_owned(), FieldValue::Text(words[1].clone())));
            layout.place(ItemKind::Note, [legend[0], legend[1] - APART], fields)?;
            for art in facts.art.iter().filter(|a| a.is_copper) {
                layout.sheet()?;
                let fields = vec![
                    scale(facts, [RIGHT - LEFT, TOP - LOW - APART]),
                    ("layer:".to_owned(), FieldValue::Choice(art.id as i32)),
                ];
                layout.place(ItemKind::FabricationView, [LEFT, TOP], fields)?;
            }
        }
        Start::Assembly => {
            layout.set(
                "parameter:Title",
                FieldValue::Text("Assembly Drawing".to_owned()),
            )?;
            let has = |is_bottom: bool| {
                facts
                    .kinds
                    .iter()
                    .flat_map(|k| &k.parts)
                    .any(|p| p.is_bottom == is_bottom)
            };
            let sides: Vec<i32> = [(0, has(false)), (1, has(true))]
                .iter()
                .filter(|(_, h)| *h)
                .map(|(s, _)| *s)
                .collect();
            let sides = if sides.is_empty() { vec![0] } else { sides };
            let own = scale(facts, [RIGHT - LEFT, TOP - LOW - APART]);
            layout.set(&own.0, own.1.clone())?;
            for (i, side) in sides.iter().enumerate() {
                if i > 0 {
                    layout.sheet()?;
                }
                let fields = vec![own.clone(), ("side:".to_owned(), FieldValue::Choice(*side))];
                layout.place(ItemKind::AssemblyView, [LEFT, TOP], fields)?;
            }
            if !facts.bom.is_empty() {
                layout.sheet()?;
                layout.place(ItemKind::BillOfMaterials, [LEFT, TOP], Vec::new())?;
            }
        }
    }
    Ok(())
}
