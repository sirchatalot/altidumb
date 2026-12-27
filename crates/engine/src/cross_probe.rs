//! Finds the same thing in another document: a symbol's footprint, a pin's pad, a net's copper.

use crate::Page;

/// The objects on `to` that stand for `object` on `from`. Empty if there are none.
pub fn counterpart(from: &Page, object: u32, to: &Page) -> Vec<u32> {
    let Some(source) = from.object(object) else {
        return Vec::new();
    };
    match source.kind {
        "Part" | "Component" => component(from, object, to).into_iter().collect(),
        "Pin" | "Pad" => {
            // The number after the last dash: designators can contain dashes themselves.
            let number = source
                .name
                .rsplit_once('-')
                .map_or(&*source.name, |(_, n)| n);
            let Some(owner) = source.owner.and_then(|o| component(from, o, to)) else {
                return Vec::new();
            };
            let same_number = |name: &str| name.rsplit_once('-').is_some_and(|(_, n)| n == number);
            let parts = to.objects.iter().enumerate().filter(|(_, o)| {
                o.owner == Some(owner) && matches!(o.kind, "Pin" | "Pad") && same_number(&o.name)
            });
            parts.map(|(i, _)| i as u32).collect()
        }
        _ => match (source.net, source.owner) {
            (Some(_), _) => {
                let name = from.net_name(object).unwrap_or_default();
                let net = to.nets.iter().find(|n| n.name.eq_ignore_ascii_case(name));
                net.map(|n| n.objects.clone()).unwrap_or_default()
            }
            // The text or drawing of a component stands for the component.
            (None, Some(owner)) => component(from, owner, to).into_iter().collect(),
            (None, None) => Vec::new(),
        },
    }
}

/// Matches components by the unique id they share, or else by designator.
///
/// A board stores the ids of the sheet symbols above a part as well, as in `\SHEET\PART`.
fn component(from: &Page, object: u32, to: &Page) -> Option<u32> {
    let source = from.object(object)?;
    let last = |id: &str| id.rsplit('\\').next().unwrap_or_default().to_owned();
    let components = || {
        let all = to.objects.iter().enumerate();
        all.filter(|(_, o)| matches!(o.kind, "Part" | "Component"))
            .map(|(i, o)| (i as u32, o))
    };
    if let Some(id) = source
        .unique_id
        .as_deref()
        .map(last)
        .filter(|id| !id.is_empty())
    {
        let same =
            || components().filter(|(_, o)| o.unique_id.as_deref().map(last) == Some(id.clone()));
        // A sheet used more than once has several, which only the designator tells apart.
        let exact = same().find(|(_, o)| o.name.eq_ignore_ascii_case(&source.name));
        if let Some((found, _)) = exact.or_else(|| same().next()) {
            return Some(found);
        }
    }
    components()
        .find(|(_, o)| o.name.eq_ignore_ascii_case(&source.name))
        .map(|(i, _)| i)
}
