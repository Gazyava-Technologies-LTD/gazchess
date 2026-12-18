use crate::{Game, power::Entry};
use gazchess_engine::Config;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Seat {
    pub id: String,
    pub name: String,
    pub version: String,
    pub sha: Option<String>,
    pub hardware: String,
    pub threads: u32,
    pub hash: u32,
    pub gpu: bool,
    #[serde(default)]
    pub batch: u32,
    #[serde(default)]
    pub network: Option<String>,
}
impl Seat {
    pub fn from(e: &Entry, threads: u32, hash: u32) -> Self {
        Self {
            id: e.id.clone(),
            name: e.name.clone(),
            version: e.version.clone(),
            sha: e.sha.clone(),
            hardware: e.hardware.clone(),
            threads,
            hash,
            gpu: e.hardware.contains("GPU"),
            batch: 0,
            network: gazchess_components::package(&e.id)
                .and_then(|p| p.weights)
                .map(|w| w.sha256.to_owned()),
        }
    }
    pub fn label(&self) -> String {
        format!(
            "{} · {} · {}T/{}M{}{}",
            self.name,
            self.version,
            self.threads,
            self.hash,
            self.network
                .as_ref()
                .map(|n| format!(" · NN {}", n.chars().take(8).collect::<String>()))
                .unwrap_or_default(),
            if self.batch == 0 {
                String::new()
            } else {
                format!(" · B{}", self.batch)
            }
        )
    }
    // Never launch paths from an archive. Only currently approved entries qualify.
    pub fn config(&self, entries: &[Entry]) -> Option<Config> {
        let e = entries.iter().find(|e| {
            e.ready
                && e.id == self.id
                && e.sha == self.sha
                && e.version == self.version
                && self.hardware == e.hardware
                && Self::from(e, self.threads, self.hash).network == self.network
        })?;
        Some(Config {
            path: e.path.clone(),
            weights: e.weights.clone(),
            expected_sha256: e.sha.clone(),
            threads: self.threads.clamp(1, 128),
            hash_mb: self.hash.clamp(1, 16384),
            ..Default::default()
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Opening {
    pub name: String,
    pub fen: String,
}
impl Opening {
    pub fn line(name: &str, moves: &str) -> Option<Self> {
        let mut game = Game::default();
        for m in moves.split_whitespace().filter(|x| !x.ends_with('.')) {
            game.record_notation(m)?;
        }
        Self::new(name, game)
    }
    pub fn new(name: &str, g: Game) -> Option<Self> {
        g.outcome().is_none().then(|| Self {
            name: name.chars().take(100).collect(),
            fen: g.fen(),
        })
    }
}
pub fn book() -> Vec<Opening> {
    [
        ("B20", "e4 c5"),
        ("C60", "e4 e5 Nf3 Nc6 Bb5"),
        ("D06", "d4 d5 c4"),
        ("A10", "c4"),
        ("C00", "e4 e6"),
        ("B10", "e4 c6"),
        ("E60", "d4 Nf6 c4 g6"),
        ("A04", "Nf3"),
        ("D00", "d4 d5"),
        ("C50", "e4 e5 Nf3 Nc6 Bc4"),
    ]
    .into_iter()
    .filter_map(|(name, line)| Opening::line(name, line))
    .collect()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tour {
    pub seats: Vec<Seat>,
    pub games: usize,
    pub clock: [u32; 2],
    pub scientific: bool,
    pub lanes: usize,
    pub openings: Vec<Opening>,
}
impl Tour {
    pub fn total(&self) -> usize {
        let n = self.seats.len();
        n * n.saturating_sub(1) / 2 * self.games
    }
    pub fn pair(&self, index: usize) -> (usize, usize, usize) {
        let n = self.seats.len();
        let pairs = n * (n - 1) / 2;
        let mut slot = index / 2 % pairs;
        let mut a = 0;
        while slot >= n - a - 1 {
            slot -= n - a - 1;
            a += 1
        }
        let b = a + slot + 1;
        let opening = index / 2 / pairs % self.openings.len();
        if index.is_multiple_of(2) {
            (a, b, opening)
        } else {
            (b, a, opening)
        }
    }
}
pub const CLOCKS: [[u32; 2]; 4] = [[60, 0], [180, 2], [600, 0], [1800, 0]];
pub fn estimate(clock: [u32; 2], games: usize, lanes: usize) -> u64 {
    (clock[0] + 40 * clock[1]) as u64 * 2 * games.div_ceil(lanes.max(1)) as u64
}
pub fn auto_clock(seconds: u64, games: usize, lanes: usize) -> [u32; 2] {
    CLOCKS
        .into_iter()
        .rev()
        .find(|&c| estimate(c, games, lanes) <= seconds)
        .unwrap_or(CLOCKS[0])
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Played {
    pub tour: i64,
    pub idx: usize,
    pub white: Seat,
    pub black: Seat,
    pub clock: [u32; 2],
    pub scientific: bool,
    pub result: String,
    pub opening: String,
    pub error: Option<String>,
}
impl Played {
    pub fn points(&self) -> Option<f64> {
        match self.result.as_str() {
            "1-0" => Some(1.),
            "0-1" => Some(0.),
            "1/2-1/2" => Some(0.5),
            _ => None,
        }
    }
}
#[derive(Default, Clone)]
pub struct Standing {
    pub wdl: [usize; 3],
    pub pairs: BTreeMap<(i64, usize), Vec<f64>>,
    pub versus: BTreeMap<String, (f64, usize)>,
}
impl Standing {
    pub fn count(&self) -> usize {
        self.wdl.iter().sum()
    }
    fn add(&mut self, game: &Played, other: String, score: f64) {
        self.wdl[if score == 1. {
            0
        } else if score == 0. {
            2
        } else {
            1
        }] += 1;
        self.pairs
            .entry((game.tour, game.idx / 2))
            .or_default()
            .push(score);
        let v = self.versus.entry(other).or_default();
        v.0 += score;
        v.1 += 1;
    }
    // Performance relative to opponents played. Half-point smoothing keeps sweeps finite.
    pub fn elo(&self) -> f64 {
        let points = self.wdl[0] as f64 + self.wdl[1] as f64 / 2.;
        400. * ((points + 0.5) / (self.count() as f64 - points + 0.5)).log10()
    }
    pub fn display(&self) -> String {
        let elo = self.elo();
        let n = self.count() as f64;
        let p = (self.wdl[0] as f64 + self.wdl[1] as f64 / 2.) / n;
        let k = self.pairs.len() as f64;
        let variance = self
            .pairs
            .values()
            .map(|g| g.iter().map(|x| x - p).sum::<f64>().powi(2))
            .sum::<f64>();
        if k < 10. || variance < 1e-10 || self.pairs.values().any(|g| g.len() != 2) {
            return format!("~{elo:+.0}");
        }
        let se = (variance * k / (k - 1.)).sqrt() / n;
        let margin = 1.96 * 400. * se / (std::f64::consts::LN_10 * p * (1. - p));
        format!("{elo:+.0} ±{margin:.0}")
    }
}
pub fn standings<'a>(games: impl Iterator<Item = &'a Played>) -> BTreeMap<String, Standing> {
    let mut scores = BTreeMap::<String, Standing>::new();
    for g in games {
        if let Some(p) = g.points() {
            let (a, b) = (g.white.label(), g.black.label());
            scores.entry(a.clone()).or_default().add(g, b.clone(), p);
            scores.entry(b).or_default().add(g, a, 1. - p);
        }
    }
    scores
}
#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn seat(i: usize) -> Seat {
        Seat {
            id: "stockfish".into(),
            name: i.to_string(),
            version: "19".into(),
            sha: None,
            hardware: "CPU".into(),
            threads: 1,
            hash: 16,
            gpu: false,
            batch: 0,
            network: None,
        }
    }
    #[test]
    fn paired_rounds() {
        let t = Tour {
            seats: (0..4).map(seat).collect(),
            games: 10,
            clock: CLOCKS[0],
            scientific: false,
            lanes: 1,
            openings: book(),
        };
        assert_eq!(t.total(), 60);
        assert_eq!(t.openings.len(), 10);
        let mut seen = std::collections::BTreeSet::new();
        for i in (0..60).step_by(2) {
            let (a, b, o) = t.pair(i);
            assert_eq!(t.pair(i + 1), (b, a, o));
            assert!(seen.insert((a, b, o)))
        }
        assert_eq!(auto_clock(1440, 12, 1), [60, 0]);
    }
    #[test]
    fn exclude_technical_and_cluster_pairs() {
        let mut games = (0..40)
            .map(|idx| Played {
                tour: 1,
                idx,
                white: seat(0),
                black: seat(1),
                clock: CLOCKS[0],
                scientific: false,
                result: if idx % 3 == 0 { "0-1" } else { "1-0" }.into(),
                opening: String::new(),
                error: None,
            })
            .collect::<Vec<_>>();
        let mut bad = games[0].clone();
        bad.result = "*".into();
        games.push(bad);
        let scores = standings(games.iter());
        let a = &scores[&seat(0).label()];
        assert_eq!(a.count(), 40);
        assert!(a.display().contains('±'));
        assert!((a.elo() + scores[&seat(1).label()].elo()).abs() < 1e-6);
    }
}
