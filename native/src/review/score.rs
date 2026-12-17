//! Review 1. Scores on disk and on the graph always describe White.
//! Only the comparison between adjacent samples changes perspective.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Score {
    Cp(i32),
    Mate { white: bool, moves: u32 },
}

impl Score {
    pub fn parse(token: &str) -> Option<Self> {
        let (negative, raw) = if let Some(s) = token.strip_prefix(['−', '-']) {
            (true, s)
        } else {
            (false, token.strip_prefix('+').unwrap_or(token))
        };
        if let Some(s) = raw.strip_prefix('M') {
            return Some(Self::Mate {
                white: !negative,
                moves: s.parse().ok()?,
            });
        }
        let (integer, decimals) = raw.split_once([',', '.'])?;
        if decimals.len() != 2
            || !integer
                .bytes()
                .chain(decimals.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let cp = integer
            .parse::<i64>()
            .ok()?
            .checked_mul(100)?
            .checked_add(decimals.parse().ok()?)?;
        Some(Self::Cp(
            i32::try_from(if negative { -cp } else { cp }).ok()?,
        ))
    }

    pub fn text(self) -> String {
        match self {
            Self::Mate { white, moves } => format!("{}M{moves}", if white { "+" } else { "−" }),
            Self::Cp(cp) => {
                let sign = if cp < 0 {
                    "−"
                } else if cp > 0 {
                    "+"
                } else {
                    ""
                };
                let n = cp.unsigned_abs();
                format!("{sign}{},{:02}", n / 100, n % 100)
            }
        }
    }

    pub fn for_mover(self, white: bool) -> Self {
        if white {
            return self;
        }
        match self {
            Self::Mate { white, moves } => Self::Mate {
                white: !white,
                moves,
            },
            Self::Cp(cp) => Self::Cp(cp.saturating_neg()),
        }
    }

    // Round the distance to the midpoint, so reversing the board always
    // produces exactly 10000 - value. No floating point threshold decisions.
    fn value(self, white: bool) -> u16 {
        let value = match self {
            Self::Mate { white: true, .. } => 10_000,
            Self::Mate { white: false, .. } => 0,
            Self::Cp(cp) => {
                let n = i64::from(cp).abs();
                let delta = (5000 * n + (n + 300) / 2) / (n + 300);
                (5000 + i64::from(cp.signum()) * delta) as u16
            }
        };
        if white { value } else { 10_000 - value }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Category {
    Best,
    Excellent,
    Good,
    Inaccuracy,
    Mistake,
    Blunder,
}
use Category::*;

impl Category {
    pub const ALL: [Self; 6] = [Best, Excellent, Good, Inaccuracy, Mistake, Blunder];
    pub fn key(self) -> &'static str {
        match self {
            Best => "review.best",
            Excellent => "review.excellent",
            Good => "review.good",
            Inaccuracy => "review.inaccuracy",
            Mistake => "review.mistake",
            Blunder => "review.blunder",
        }
    }
    pub fn error(self) -> bool {
        matches!(self, Inaccuracy | Mistake | Blunder)
    }
    pub fn threshold(self) -> &'static str {
        match self {
            Best => "best_reason",
            Excellent => "excellent_reason",
            Good => "good_reason",
            Inaccuracy => "inaccuracy_reason",
            Mistake => "mistake_reason",
            Blunder => "blunder_reason",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Grade {
    pub kind: Category,
    pub loss: u16,
}

impl Grade {
    pub fn compare(
        before: Option<Score>,
        after: Option<Score>,
        white: bool,
        best: bool,
    ) -> Option<Self> {
        let raw = before?.value(white).saturating_sub(after?.value(white));
        Some(Self::of(raw, best))
    }
    fn of(loss: u16, best: bool) -> Self {
        if best {
            return Self {
                kind: Best,
                loss: 0,
            };
        }
        let kind = match loss {
            0..=200 => Excellent,
            201..=500 => Good,
            501..=1000 => Inaccuracy,
            1001..=2000 => Mistake,
            _ => Blunder,
        };
        Self { kind, loss }
    }
    pub fn accuracy(self) -> u16 {
        10_000u16.saturating_sub(self.loss * 3)
    }
}

#[derive(Default)]
pub(super) struct Stats {
    pub total: usize,
    pub evaluated: usize,
    pub counts: [usize; 6],
    sum: u64,
}

impl Stats {
    pub fn record(&mut self, grade: Option<Grade>) {
        self.total += 1;
        if let Some(g) = grade {
            self.evaluated += 1;
            self.sum += u64::from(g.accuracy());
            self.counts[g.kind as usize] += 1;
        }
    }
    pub fn accuracy(&self) -> Option<u16> {
        let n = self.evaluated as u64;
        (n > 0).then(|| ((self.sum + n / 2) / n) as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Score::Cp;

    #[test]
    fn signs_and_exact_thresholds() {
        for (n, kind) in [
            (0, Excellent),
            (200, Excellent),
            (201, Good),
            (500, Good),
            (501, Inaccuracy),
            (1000, Inaccuracy),
            (1001, Mistake),
            (2000, Mistake),
            (2001, Blunder),
            (10000, Blunder),
        ] {
            assert_eq!(Grade::of(n, false).kind, kind);
        }
        let grade = |a, b, w| Grade::compare(Some(Cp(a)), Some(Cp(b)), w, false).unwrap();
        assert_eq!(grade(0, 300, false), grade(0, -300, true));
        assert_eq!(grade(0, 300, false).loss, 2500);
        assert_eq!(grade(0, 300, false).accuracy(), 2500);
        assert_eq!(grade(0, 300, true).kind, Excellent);
        assert_eq!(grade(i32::MAX, i32::MIN, true).accuracy(), 0);
        assert_eq!(Grade::of(5000, true).kind, Best);
        assert_eq!(Grade::of(5000, true).loss, 0);
        for n in [1, 25, 100, 300, -30, i32::MIN, i32::MAX] {
            assert_eq!(Score::parse(&Cp(n).text()), Some(Cp(n)));
        }
        for bad in ["", "0", "inf", "M", "1.2", "M-2", "−−1,00"] {
            assert!(Score::parse(bad).is_none());
        }
    }

    #[test]
    fn mates_missing_data_and_side_totals() {
        let mate = Score::parse("−M0");
        assert_eq!(mate.unwrap().text(), "−M0");
        let equal = Some(Cp(0));
        let lost = Grade::compare(equal, mate, true, false);
        assert_eq!(lost.unwrap().kind, Blunder);
        assert_eq!(
            Grade::compare(mate, Score::parse("−M4"), false, false)
                .unwrap()
                .loss,
            0
        );
        assert_eq!(Grade::compare(None, mate, false, true), None);
        assert_eq!(Grade::compare(equal, None, true, false), None);
        let mut stats = Stats::default();
        stats.record(None);
        assert_eq!(stats.accuracy(), None);
        stats.record(lost);
        stats.record(Grade::compare(equal, equal, true, true));
        assert_eq!(stats.total, 3);
        assert_eq!(stats.counts.iter().sum::<usize>(), stats.evaluated);
        assert_eq!(stats.accuracy(), Some(5000));
    }
}
