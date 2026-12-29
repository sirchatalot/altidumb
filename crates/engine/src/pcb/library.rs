//! Turns a component on a board back into a library footprint.

use std::collections::BTreeSet;

use altium_io::Params;

use super::source::models;
use super::{Board, COMPONENTS};
use crate::Kind;
use crate::edit::Clipboard;
use crate::footprint::{Footprint, Object};
use crate::library::{Carried, Outcomes, Streams};
use crate::symbol::Motion;

impl Board<'_> {
    /// Makes a footprint from the first component with each, as it would be on the top and not turned.
    pub fn footprints(&mut self) -> Outcomes<Vec<Clipboard>> {
        let models = models(self.package, "/Models");
        let count = self.list(COMPONENTS)?.items.len();
        let mut names = BTreeSet::new();
        let mut found = Vec::new();
        for component in 0..count {
            let fields = self.fields(COMPONENTS, component)?;
            let name = fields.get("PATTERN").unwrap_or_default();
            if name.trim().is_empty() || !names.insert(name.trim().to_uppercase()) {
                continue;
            }
            let (streams, used) = self.footprint_of(component, &name, &fields)?;
            let used = used.iter().filter_map(|id| models.get_key_value(id));
            found.push(Clipboard {
                component: Some((Kind::FootprintLibrary, name, streams)),
                carried: Carried {
                    models: used
                        .map(|(id, model)| (id.clone(), model.clone()))
                        .collect(),
                    fonts: None,
                },
                ..Clipboard::default()
            });
        }
        Ok(found)
    }

    /// The streams of a footprint, and the ids of the models it has.
    fn footprint_of(
        &mut self,
        component: usize,
        name: &str,
        fields: &Params,
    ) -> Outcomes<(Streams, Vec<String>)> {
        let (x, y) = self.origin(component)?;
        let degrees = super::place::number(fields, "ROTATION").rem_euclid(360.0);
        let is_bottom = (fields.get("LAYER")).is_some_and(|l| l.eq_ignore_ascii_case("BOTTOM"));
        let pairs = self.layer_pairs()?;
        let around = [0.0; 2];
        let mut objects = Vec::new();
        for id in self.members(super::IN_COMPONENT, component)? {
            let copied = self.copy_thing(id)?;
            let mut thing = copied.thing;
            // Only boards have these.
            if thing.shape.is_designator() || thing.shape.is_comment() {
                continue;
            }
            thing.set_links(None, None, None);
            thing.apply(Motion::Move { by: [-x, -y] });
            if degrees != 0.0 {
                let degrees = 360.0 - degrees;
                thing.apply(Motion::Rotate { degrees, around });
            }
            if is_bottom {
                thing.apply(Motion::FlipX { around });
                thing.flip_side(&pairs);
            }
            objects.push(Object::from_board(
                thing.shape,
                thing.text,
                &copied.extended,
            ));
        }
        let used = objects.iter().filter_map(|o| o.shape.model()).collect();
        let get = |key: &str| fields.get(key).filter(|v| !v.trim().is_empty());
        let mut streams = Footprint::blank(name);
        let before = Footprint::load(&streams)?;
        let mut footprint = before.clone();
        footprint.fill(objects);
        if let Some(height) = get("HEIGHT") {
            footprint.set_param("HEIGHT", &height);
        }
        if let Some(description) = get("FOOTPRINTDESCRIPTION") {
            footprint.set_param("DESCRIPTION", &description);
        }
        for (stream, data) in footprint.changes(&before) {
            match data {
                Some(data) => streams.insert(stream, data),
                None => streams.remove(&stream),
            };
        }
        Ok((streams, used))
    }
}
