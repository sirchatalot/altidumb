//! How large pads have to be, by IPC-7351B. All lengths are in millimeters.
//!
//! Checked against published land patterns, and against footprints that Altium's own wizard made for the samples:
//! see `tests/wizard.rs`. The goals of MELF, molded and grid array packages have no such reference, which is why
//! the wizard shows them and lets one change them.

use serde::{Deserialize, Serialize};

/// The least and the most that a datasheet allows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub min: f64,
    pub max: f64,
}

impl Range {
    pub fn new(min: f64, max: f64) -> Self {
        Self { min, max }
    }

    pub fn middle(self) -> f64 {
        (self.min + self.max) / 2.0
    }

    fn tolerance(self) -> f64 {
        self.max - self.min
    }
}

/// How much room there is for solder. Altium's names have `L` for the high density with the least of it, `N`
/// and `M`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Density {
    Most,
    #[default]
    Nominal,
    Least,
}

impl Density {
    pub fn letter(self) -> char {
        match self {
            Self::Most => 'M',
            Self::Nominal => 'N',
            Self::Least => 'L',
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Most => "IPC Low Density",
            Self::Nominal => "IPC Medium Density",
            Self::Least => "IPC High Density",
        }
    }

    fn of([most, nominal, least]: [f64; 3], density: Self) -> f64 {
        match density {
            Self::Most => most,
            Self::Nominal => nominal,
            Self::Least => least,
        }
    }
}

/// The forms of a terminal, which have different goals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Terminal {
    GullWing,
    FineGullWing,
    Chip,
    SmallChip,
    Melf,
    /// Flat leads that are bent under the body, as those of tantalum capacitors.
    Inward,
    NoLead,
    Ball,
}

/// How far solder has to reach past a terminal, at its end, behind it, and beside it, and how much room there
/// is around everything.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Goals {
    pub toe: f64,
    pub heel: f64,
    pub side: f64,
    pub courtyard: f64,
}

impl Goals {
    pub fn of(terminal: Terminal, density: Density) -> Self {
        let usual = [0.50, 0.25, 0.10];
        let small = [0.20, 0.15, 0.10];
        let (toe, heel, side, courtyard) = match terminal {
            Terminal::GullWing => (
                [0.55, 0.35, 0.15],
                [0.45, 0.35, 0.25],
                [0.05, 0.03, 0.01],
                usual,
            ),
            Terminal::FineGullWing => (
                [0.55, 0.35, 0.15],
                [0.45, 0.35, 0.25],
                [0.01, -0.02, -0.04],
                usual,
            ),
            Terminal::Chip => ([0.55, 0.35, 0.15], [0.0; 3], [0.05, 0.0, -0.05], usual),
            Terminal::SmallChip => ([0.30, 0.20, 0.10], [0.0; 3], [0.05, 0.0, -0.05], small),
            Terminal::Melf => (
                [0.60, 0.40, 0.20],
                [0.20, 0.10, 0.02],
                [0.10, 0.05, 0.01],
                usual,
            ),
            Terminal::Inward => (
                [0.25, 0.15, 0.07],
                [0.80, 0.50, 0.20],
                [0.01, -0.05, -0.10],
                usual,
            ),
            Terminal::NoLead => ([0.40, 0.30, 0.20], [0.0; 3], [-0.04; 3], usual),
            Terminal::Ball => ([0.0; 3], [0.0; 3], [0.0; 3], [2.0, 1.0, 0.5]),
        };
        let own = |values| Density::of(values, density);
        Self {
            toe: own(toe),
            heel: own(heel),
            side: own(side),
            courtyard: own(courtyard),
        }
    }
}

/// How exactly boards are made, and parts placed on them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tolerances {
    pub fabrication: f64,
    pub placement: f64,
}

impl Default for Tolerances {
    fn default() -> Self {
        Self {
            fabrication: 0.10,
            placement: 0.05,
        }
    }
}

/// The pads of two rows that face each other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Land {
    /// From the middle to the middle of a pad.
    pub away: f64,
    /// Along the lead, and across it.
    pub length: f64,
    pub width: f64,
}

/// What a datasheet says about two rows of terminals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rows {
    /// Between the ends of opposite terminals.
    pub span: Range,
    /// How long the part of a terminal is that lies on the board.
    pub terminal: Range,
    pub width: Range,
    /// How wide the body is, if solder has to stay out from under it.
    pub body: Option<f64>,
}

fn rounded(value: f64, to: f64) -> f64 {
    (value / to).round() * to
}

impl Rows {
    /// `step` is what sizes are rounded to.
    pub fn land(&self, goals: &Goals, tolerances: Tolerances, step: f64) -> Land {
        let Tolerances {
            fabrication,
            placement,
        } = tolerances;
        let all = |own: f64| own.hypot(fabrication).hypot(placement);
        let outer = self.span.min + 2.0 * goals.toe + all(self.span.tolerance());
        // The space between terminals. Its tolerance is that of three lengths, which don't all add up.
        let space = Range::new(
            self.span.min - 2.0 * self.terminal.max,
            self.span.max - 2.0 * self.terminal.min,
        );
        let likely = self
            .span
            .tolerance()
            .hypot(self.terminal.tolerance() * f64::sqrt(2.0));
        let most = space.middle() + likely / 2.0;
        let mut inner = most - 2.0 * goals.heel - all(likely);
        // A lead that can end under the body would lift it, so its pad ends where that begins.
        if let Some(body) = self.body.filter(|body| space.min < *body) {
            inner = inner.max(body);
        }
        // Pads must not touch, whatever the numbers say.
        let inner = inner.max(0.2).min(outer - 2.0 * step);
        let width = self.width.min + 2.0 * goals.side + all(self.width.tolerance());
        Land {
            away: (outer + inner) / 4.0,
            length: rounded((outer - inner) / 2.0, step).max(step),
            width: rounded(width, step).max(step),
        }
        .on_grid(step)
    }
}

impl Land {
    fn on_grid(self, step: f64) -> Self {
        Self {
            away: rounded(self.away, step / 2.0),
            ..self
        }
    }
}

/// How wide the pad for a ball is. Balls that melt spread over it, so it is smaller than them.
pub fn ball_pad(ball: f64) -> f64 {
    let less = match ball {
        b if b >= 0.55 => 0.25,
        b if b >= 0.35 => 0.20,
        _ => 0.15,
    };
    rounded(ball * (1.0 - less), 0.05).max(0.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, by: f64) {
        assert!((a - b).abs() <= by, "{a} instead of {b}");
    }

    #[test]
    fn known_land_patterns_come_out() {
        let tolerances = Tolerances::default();
        let nominal = |t| Goals::of(t, Density::Nominal);
        // QFP50P1200X1200X160-64N: pads of 1.5 by 0.3, 11.4 apart.
        let lqfp = Rows {
            span: Range::new(11.8, 12.2),
            terminal: Range::new(0.45, 0.75),
            width: Range::new(0.17, 0.27),
            body: Some(10.2),
        };
        let land = lqfp.land(&nominal(Terminal::FineGullWing), tolerances, 0.05);
        near(2.0 * land.away, 11.4, 0.06);
        near(land.length, 1.5, 0.06);
        near(land.width, 0.3, 0.001);
        // SOIC127P600X175-8N: pads of 1.55 by 0.6, 5.4 apart.
        let soic = Rows {
            span: Range::new(5.8, 6.2),
            terminal: Range::new(0.4, 1.27),
            width: Range::new(0.31, 0.51),
            body: Some(4.0),
        };
        let land = soic.land(&nominal(Terminal::GullWing), tolerances, 0.05);
        near(2.0 * land.away, 5.45, 0.06);
        near(land.length, 1.45, 0.11);
        near(land.width, 0.6, 0.001);
        // QFN50P500X500X80-33N: pads of 0.85 by 0.3, 4.85 apart.
        let qfn = Rows {
            span: Range::new(4.9, 5.1),
            terminal: Range::new(0.3, 0.5),
            width: Range::new(0.18, 0.3),
            body: None,
        };
        let land = qfn.land(&nominal(Terminal::NoLead), tolerances, 0.05);
        near(2.0 * land.away, 4.85, 0.06);
        near(land.length, 0.85, 0.051);
        near(land.width, 0.3, 0.051);
    }

    #[test]
    fn nonsense_still_has_pads_apart() {
        let odd = Rows {
            span: Range::new(1.0, 1.0),
            terminal: Range::new(5.0, 5.0),
            width: Range::new(0.0, 0.0),
            body: None,
        };
        let land = odd.land(&Goals::default(), Tolerances::default(), 0.05);
        assert!(land.away - land.length / 2.0 > 0.0, "{land:?}");
        assert!(land.length > 0.0 && land.width > 0.0);
    }
}
