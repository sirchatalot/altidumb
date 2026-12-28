//! Differential pairs: two nets that belong together, under a name.

use std::collections::BTreeSet;

use altium_io::{Params, Record};
use serde::{Deserialize, Serialize};

use super::Board;
use crate::edit::Fault;
use crate::library::Outcomes;
use crate::symbol::unique_id;

const PAIRS: &str = "DifferentialPairs6";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pair {
    pub name: String,
    pub positive: String,
    pub negative: String,
}

fn read(record: &Record) -> Option<Pair> {
    let fields = record.params()?;
    let get = |key: &str| fields.get(key).unwrap_or_default();
    Some(Pair {
        name: get("NAME"),
        positive: get("POSITIVENETNAME"),
        negative: get("NEGATIVENETNAME"),
    })
}

impl Pair {
    /// Whether a net is one of the two.
    pub fn has(&self, net: &str) -> bool {
        let same = |own: &str| own.eq_ignore_ascii_case(net);
        same(&self.positive) || same(&self.negative)
    }
}

impl Board<'_> {
    /// Makes the pairs what they should be. Those that aren't listed are removed.
    pub fn set_pairs(&mut self, wanted: &[Pair]) -> Outcomes<()> {
        for (at, pair) in wanted.iter().enumerate() {
            if pair.name.trim().is_empty() || pair.name.contains(['|', '\0']) {
                return Err(Fault::NoName);
            }
            if pair.positive.eq_ignore_ascii_case(&pair.negative) {
                return Err(Fault::Pair("it needs two different nets"));
            }
            for net in [&pair.positive, &pair.negative] {
                if self.net_named(net)?.is_none() {
                    return Err(Fault::Pair("one of its nets isn't on the board"));
                }
                if wanted[..at].iter().any(|p| p.has(net)) {
                    return Err(Fault::Pair("one of its nets belongs to another pair"));
                }
            }
            if wanted[..at]
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(&pair.name))
            {
                return Err(Fault::Pair("there is another one with its name"));
            }
        }
        let list = self.list(PAIRS)?;
        let now: Vec<_> = list.items.iter().map(read).collect();
        let is_kept = |pair: &Option<Pair>| pair.as_ref().is_none_or(|p| wanted.contains(p));
        let gone: BTreeSet<_> = (0..now.len()).filter(|i| !is_kept(&now[*i])).collect();
        super::retain(list, &gone);
        let keepout = if self.is_newer()? {
            "KEEPOUT=FALSE|"
        } else {
            ""
        };
        for pair in wanted
            .iter()
            .filter(|p| !now.iter().flatten().any(|n| n == *p))
        {
            let fields = format!(
                "|SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|{keepout}\
                 UNIONINDEX=0|POSITIVENETNAME=|NEGATIVENETNAME=|NAME=|GATHERCONTROL=FALSE|UNIQUEID={}\0",
                unique_id()
            );
            let mut fields = Params::parse(fields.as_bytes());
            fields.set("POSITIVENETNAME", &pair.positive);
            fields.set("NEGATIVENETNAME", &pair.negative);
            fields.set("NAME", &pair.name);
            self.list(PAIRS)?.items.push(Record::from_params(&fields));
        }
        Ok(())
    }
}
