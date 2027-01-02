//! What to look at before a board is ordered: the mistakes that cost a second order, and what the form asks for.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::drc::Check;
use super::{Board, Item, Link, SPLIT_PLANE, layers, polygon_name};
use crate::copper::{Copper, Index, Outline, groups, inside, missing};
use crate::{Page, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    Fine,
    /// Often meant, but worth a look.
    Look,
    /// The board won't work, or can't be made.
    Wrong,
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Advice {
    pub verdict: Verdict,
    /// What was looked at.
    pub what: &'static str,
    pub text: String,
    /// What it is about, on the page.
    pub objects: Vec<u32>,
}

/// The list, and what manufacturers ask for: names and values.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Readiness {
    pub advice: Vec<Advice>,
    pub order: Vec<(&'static str, Value)>,
}

fn count(number: usize, one: &str, many: &str) -> String {
    match number {
        1 => format!("1 {one}"),
        _ => format!("{number} {many}"),
    }
}

/// The first few names, and how many more there are.
fn list(names: &BTreeSet<String>) -> String {
    const FEW: usize = 6;
    let first: Vec<_> = names.iter().take(FEW).map(String::as_str).collect();
    match names.len().saturating_sub(FEW) {
        0 => first.join(", "),
        more => format!("{} and {more} more", first.join(", ")),
    }
}

impl Board {
    pub(super) fn readiness(&self, page: &Page) -> Readiness {
        let pieces = page.copper();
        let mut advice = vec![self.outline_advice()];
        advice.push(self.rule_advice(page));
        advice.push(self.unrouted_advice(pieces));
        advice.push(self.polygon_advice());
        advice.extend(self.outside_advice(page, pieces));
        advice.push(self.designator_advice(page));
        advice.push(self.text_advice(page));
        advice.push(self.font_advice());
        Readiness {
            advice,
            order: self.order_form(page),
        }
    }

    /// Objects of the board itself, and not of boards inside a panel.
    fn own_items<'a>(&'a self, page: &'a Page) -> impl Iterator<Item = (u32, &'a Item)> {
        let all = self.items.iter().enumerate();
        let own = all.filter(|(object, _)| page.objects[*object].record.is_some());
        own.map(|(object, item)| (object as u32, item))
    }

    fn outline_advice(&self) -> Advice {
        let (verdict, text) = match self.edges.first() {
            None => (Verdict::Wrong, "The board has no outline.".to_owned()),
            Some(_) => {
                let cutouts = self.edges.len() - 1;
                let text = match cutouts {
                    0 => "The board has an outline.".to_owned(),
                    _ => format!(
                        "The board has an outline, and {}.",
                        count(cutouts, "cutout", "cutouts")
                    ),
                };
                (Verdict::Fine, text)
            }
        };
        Advice {
            verdict,
            what: "Board shape",
            text,
            objects: Vec::new(),
        }
    }

    fn rule_advice(&self, page: &Page) -> Advice {
        let what = "Design rules";
        if self.design.rules.is_empty() {
            return Advice {
                verdict: Verdict::Look,
                what,
                text: "This board has no design rules, so nothing was checked.".to_owned(),
                objects: Vec::new(),
            };
        }
        let found = page.check_rule_set(crate::RuleSet::Batch);
        // Connections that are missing have a line of their own.
        let is_other = |v: &&crate::Violation| !matches!(&*v.rule, "UnRoutedNet" | "");
        let found: Vec<_> = found.iter().filter(is_other).collect();
        let errors = found.iter().filter(|v| v.level != crate::Level::Warning);
        let errors: Vec<_> = errors.collect();
        if errors.is_empty() {
            return Advice {
                verdict: Verdict::Fine,
                what,
                text: "No rule is broken.".to_owned(),
                objects: Vec::new(),
            };
        }
        let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
        for violation in &errors {
            *kinds
                .entry(crate::pcb::rule_label(&violation.rule))
                .or_default() += 1;
        }
        let kinds: Vec<_> = kinds
            .iter()
            .map(|(kind, n)| format!("{kind} {n}"))
            .collect();
        // Shorts and copper that is too close break boards. The rest is often accepted.
        let is_electrical = |rule: &str| matches!(rule, "ShortCircuit" | "Clearance");
        Advice {
            verdict: match errors.iter().any(|v| is_electrical(&v.rule)) {
                true => Verdict::Wrong,
                false => Verdict::Look,
            },
            what,
            text: format!(
                "{}: {}.",
                count(errors.len(), "violation", "violations"),
                kinds.join(", ")
            ),
            objects: errors.iter().flat_map(|v| v.objects.clone()).collect(),
        }
    }

    fn unrouted_advice(&self, pieces: &[Copper]) -> Advice {
        let mut together = groups(pieces, &Index::new(pieces));
        super::planes::join(pieces, &mut together, &self.planes);
        let lines = missing(pieces, &together);
        let nets: BTreeSet<u32> = lines.iter().map(|l| l.net).collect();
        let is_end = |p: &&Copper| {
            let ends = lines.iter().filter(|l| p.net == Some(l.net));
            ends.into_iter()
                .any(|l| p.anchors.contains(&l.from) || p.anchors.contains(&l.to))
        };
        let (verdict, text) = match lines.len() {
            0 => (Verdict::Fine, "All nets are connected.".to_owned()),
            n => (
                Verdict::Wrong,
                format!(
                    "{} missing, in {}.",
                    count(n, "connection is", "connections are"),
                    count(nets.len(), "net", "nets")
                ),
            ),
        };
        Advice {
            verdict,
            what: "Connections",
            text,
            objects: pieces.iter().filter(is_end).map(|p| p.object).collect(),
        }
    }

    fn polygon_advice(&self) -> Advice {
        let parts = &self.parts;
        let poured: BTreeSet<usize> = {
            let regions = parts.regions.iter().filter_map(|r| Link::of(r).polygon);
            let tracks = (0..parts.tracks.len()).map(Item::Track);
            regions
                .chain(tracks.filter_map(|t| parts.polygon_of(&t)))
                .collect()
        };
        let mut names = BTreeSet::new();
        for (i, polygon) in parts.polygons.iter().enumerate().take(self.own_polygons) {
            if polygon.polygon_type != SPLIT_PLANE && (polygon.is_hidden || !poured.contains(&i)) {
                let name = polygon_name(polygon).filter(|n| !n.is_empty());
                let what = if polygon.is_hidden {
                    "shelved"
                } else {
                    "not poured"
                };
                names.insert(format!(
                    "{} ({what})",
                    name.unwrap_or(format!("polygon {}", i + 1))
                ));
            }
        }
        Advice {
            verdict: if names.is_empty() {
                Verdict::Fine
            } else {
                Verdict::Look
            },
            what: "Polygons",
            text: match (names.is_empty(), self.own_polygons) {
                (true, 0) => "There are none.".to_owned(),
                (true, _) => "All of them have copper.".to_owned(),
                (false, _) => format!("Without copper: {}.", list(&names)),
            },
            objects: Vec::new(),
        }
    }

    /// Parts and copper that the board's edge leaves out.
    fn outside_advice(&self, page: &Page, pieces: &[Copper]) -> Vec<Advice> {
        let Some(edge) = self.edges.first() else {
            return Vec::new();
        };
        let ring: Vec<_> = edge.iter().chain(edge.first()).copied().collect();
        let ring = Copper::new(0, None, u32::MAX, Outline::line(ring, 0.0), Vec::new());
        // Outside, and not across the edge, as the pads of connectors are.
        let is_out = |piece: &Copper| {
            let out = piece
                .outline
                .points
                .first()
                .is_some_and(|p| !inside(edge, *p));
            out && piece.distance(&ring, 0.0).is_none()
        };
        let own = |p: &&Copper| {
            page.objects
                .get(p.object as usize)
                .is_some_and(|o| o.record.is_some())
        };
        let out: Vec<_> = pieces.iter().filter(own).filter(|p| is_out(p)).collect();
        let owner = |p: &Copper| page.objects[p.object as usize].owner;
        let components: BTreeSet<u32> = out.iter().filter_map(|p| owner(p)).collect();
        let names = components
            .iter()
            .map(|c| page.objects[*c as usize].name.clone());
        let names: BTreeSet<String> = names.collect();
        let loose: BTreeSet<u32> = out
            .iter()
            .filter(|p| owner(p).is_none())
            .map(|p| p.object)
            .collect();
        let parts = Advice {
            verdict: if names.is_empty() {
                Verdict::Fine
            } else {
                Verdict::Look
            },
            what: "Parts",
            text: match names.is_empty() {
                true => "All pads are on the board.".to_owned(),
                false => format!("With pads outside the board: {}.", list(&names)),
            },
            objects: components.into_iter().collect(),
        };
        let copper = Advice {
            verdict: Verdict::Look,
            what: "Copper outside the board",
            text: format!(
                "{} outside.",
                count(loose.len(), "object is", "objects are")
            ),
            objects: loose.iter().copied().collect(),
        };
        let has_loose = !loose.is_empty();
        [Some(parts), has_loose.then_some(copper)]
            .into_iter()
            .flatten()
            .collect()
    }

    fn designator_advice(&self, page: &Page) -> Advice {
        let mut seen: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
        for (object, item) in self.own_items(page) {
            if matches!(item, Item::Component(_)) {
                seen.entry(&page.objects[object as usize].name)
                    .or_default()
                    .push(object);
            }
        }
        let is_bad = |name: &str, objects: &[u32]| {
            name.is_empty() || name.ends_with('?') || objects.len() > 1
        };
        let bad: Vec<_> = seen.iter().filter(|(name, o)| is_bad(name, o)).collect();
        let names = bad.iter().map(|(name, _)| match name.is_empty() {
            true => "(none)".to_owned(),
            false => (**name).to_owned(),
        });
        let names: BTreeSet<String> = names.collect();
        Advice {
            verdict: if names.is_empty() {
                Verdict::Fine
            } else {
                Verdict::Look
            },
            what: "Designators",
            text: match names.is_empty() {
                true => "Each part has one of its own.".to_owned(),
                false => format!("Missing or there twice: {}.", list(&names)),
            },
            objects: bad
                .into_iter()
                .flat_map(|(_, objects)| objects.clone())
                .collect(),
        }
    }

    /// Texts that can only be read from the wrong side of the board.
    fn text_advice(&self, page: &Page) -> Advice {
        let mut objects = Vec::new();
        for (object, item) in self.own_items(page) {
            let &Item::Text(i) = item else { continue };
            let text = &self.parts.texts[i];
            let is_bottom = match text.layer {
                layers::TOP | layers::TOP_OVERLAY | layers::TOP_SOLDER => false,
                layers::BOTTOM | layers::BOTTOM_OVERLAY | layers::BOTTOM_SOLDER => true,
                _ => continue,
            };
            let component = page.objects[object as usize]
                .owner
                .map(|o| &self.items[o as usize]);
            let is_hidden = match component {
                Some(&Item::Component(c)) => {
                    let c = &self.parts.components[c];
                    text.is_designator && !c.name_on || text.is_comment && !c.comment_on
                }
                _ => false,
            };
            let has_letters = text.text.chars().any(char::is_alphanumeric);
            if text.is_mirrored != is_bottom && has_letters && !is_hidden {
                objects.push(object);
            }
        }
        Advice {
            verdict: if objects.is_empty() {
                Verdict::Fine
            } else {
                Verdict::Look
            },
            what: "Texts",
            text: match objects.len() {
                0 => "All can be read from their side.".to_owned(),
                n => format!("{} the wrong way around.", count(n, "text is", "texts are")),
            },
            objects,
        }
    }

    fn font_advice(&self) -> Advice {
        let fonts = self.used_fonts().into_iter();
        let missing: Vec<_> = fonts
            .filter(|f| f.source == super::FontSource::Replacement)
            .collect();
        let names: BTreeSet<_> = missing.iter().map(|f| f.name.clone()).collect();
        Advice {
            verdict: if missing.is_empty() {
                Verdict::Fine
            } else {
                Verdict::Look
            },
            what: "Fonts",
            text: if missing.is_empty() {
                "All are in the file or on this computer.".to_owned()
            } else {
                format!(
                    "These fonts are neither in the file nor on this computer: {}. Other letters are used instead, \
                     also in files for manufacturing.",
                    list(&names)
                )
            },
            objects: missing.into_iter().flat_map(|f| f.objects).collect(),
        }
    }

    /// What the form of a manufacturer asks for.
    fn order_form(&self, page: &Page) -> Vec<(&'static str, Value)> {
        let mut form = Vec::new();
        if let Some(edge) = self.edges.first() {
            let [left, bottom, right, top] = crate::copper::bounds(edge);
            form.push(("Width", Value::Length(right - left)));
            form.push(("Height", Value::Length(top - bottom)));
        }
        let stack = &self.stack.layers;
        let copper = stack.iter().filter(|l| l.kind.is_copper()).count();
        form.push(("Copper layers", Value::Text(copper.to_string())));
        let thick: f64 = stack.iter().filter_map(|l| l.thickness).sum();
        if thick > 0.0 {
            form.push(("Thickness", Value::Length((thick * 100.0).round() / 100.0)));
        }
        let mut sizes = BTreeSet::new();
        let mut narrowest = f64::MAX;
        for (_, item) in self.own_items(page) {
            let raw = |c: altium::Coord| (c.to_mils() * 100.0).round() as i64;
            match *item {
                Item::Pad(i) => drop(sizes.insert(raw(self.parts.pads[i].hole_size))),
                Item::Via(i) => drop(sizes.insert(raw(self.parts.vias[i].hole_size))),
                Item::Track(i) => {
                    let track = &self.parts.tracks[i];
                    let is_copper = (layers::TOP..=layers::BOTTOM).contains(&track.layer);
                    if is_copper && track.net.is_some() && self.parts.polygon_of(item).is_none() {
                        narrowest = narrowest.min(track.width.to_mils());
                    }
                }
                _ => {}
            }
        }
        sizes.remove(&0);
        if let Some(least) = sizes.first() {
            form.push(("Smallest hole", Value::Length(*least as f64 / 100.0)));
            form.push(("Hole sizes", Value::Text(sizes.len().to_string())));
        }
        if narrowest < f64::MAX {
            form.push(("Narrowest track", Value::Length(narrowest)));
        }
        let check = Check::new(self, page);
        let subject = check.subject_of("", layers::TOP);
        let rule = check.rule_among("Clearance", &subject, &subject);
        if let Some(gap) = rule.and_then(|r| r.length("GAP")) {
            form.push(("Usual clearance", Value::Length(gap)));
        }
        form
    }
}
