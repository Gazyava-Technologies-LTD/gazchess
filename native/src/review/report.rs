use super::{
    sample::{Sample, chess},
    score::{Grade, Stats},
};
use crate::{Game, power, preferences};
use gazchess_pgn::{MAX_MOVES, NodeId};
use gpui::App;
use serde::{Deserialize, Serialize};
use shakmaty::Position;
use std::collections::BTreeSet;

pub(super) const METHOD: u16 = 1;
pub(super) const MAX_BYTES: usize = 32 * 1024 * 1024;

// In particular, never persist or launch executable paths from the library.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Profile {
    pub id: String,
    pub name: String,
    pub version: String,
    pub digest: Option<String>,
    pub weights: Option<String>,
    pub profile: String,
    pub ms: u32,
    pub depth: Option<u32>,
    pub threads: u32,
    pub hash_mb: u32,
    pub multipv: u32,
}
impl Profile {
    pub fn from_plan(plan: &power::Plan, cx: &App) -> Self {
        let version = power::entries(cx)
            .into_iter()
            .find(|e| e.id == plan.id)
            .map_or_else(String::new, |e| e.version);
        let weights = plan.weights.as_ref().and_then(|path| {
            power::hub(cx)
                .inventory
                .installed
                .iter()
                .find(|i| &i.path == path)
                .map(|i| i.sha256.clone())
        });
        Self {
            id: plan.id.clone(),
            name: plan.name.clone(),
            version,
            digest: plan.sha.clone(),
            weights,
            profile: preferences::current(cx).engines.review.profile.clone(),
            ms: plan.ms,
            depth: plan.depth,
            threads: plan.threads,
            hash_mb: plan.hash_mb,
            multipv: plan.multipv,
        }
    }
    fn valid(&self) -> bool {
        power::PROFILES.contains(&self.profile.as_str())
            && (1..=128).contains(&self.threads)
            && (1..=16384).contains(&self.hash_mb)
            && (1..=32).contains(&self.multipv)
            && (50..=600000).contains(&self.ms)
            && self.depth.is_none_or(|depth| (1..=128).contains(&depth))
            && [&self.name, &self.id, &self.version]
                .into_iter()
                .all(|s| s.len() <= 1024 && !s.chars().any(char::is_control))
            && self
                .digest
                .iter()
                .chain(self.weights.iter())
                .all(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Saved {
    #[serde(default)]
    pub checkpoint_run: String,
    pub(super) method: u16,
    pub(super) profile: Profile,
    pub(super) nodes: Vec<NodeId>,
    pub(super) root: String,
    pub(super) played: Vec<String>,
    pub(super) samples: Vec<Sample>,
}

impl Saved {
    pub fn valid_nodes(nodes: &[NodeId]) -> bool {
        (2..=MAX_MOVES + 1).contains(&nodes.len())
            && nodes.first() == Some(&0)
            && nodes.iter().copied().collect::<BTreeSet<_>>().len() == nodes.len()
    }
    pub fn matches(&self, game: &Game, nodes: &[NodeId]) -> bool {
        self.nodes == nodes
            && self.root == game.at_ply(0).unwrap().fen()
            && self.played == game.uci_line()
    }
    pub fn complete(&self) -> bool {
        self.samples.len() == self.nodes.len()
    }
    // Leave room for all requested MultiPV lines, including metadata, even
    // on very long games. One canonical UCI move occupies at most eight bytes.
    pub fn limit(&self) -> usize {
        let bytes = (MAX_BYTES - 16384) / self.nodes.len();
        let per_line = bytes.saturating_sub(200) / self.profile.multipv as usize;
        (per_line.saturating_sub(99) / 8).clamp(1, 32)
    }
}

pub(super) struct Decision {
    pub fen: String,
    pub white: bool,
    pub forced: bool,
    pub san: String,
    pub grade: Option<Grade>,
}

impl Decision {
    pub fn mistake(&self) -> bool {
        self.grade.is_some_and(|g| g.kind.error())
    }
}

pub(super) struct Report {
    pub data: Saved,
    pub cursor: Game,
    pub stats: [Stats; 2],
    pub rows: Vec<Decision>,
    pending: Option<Decision>,
}

impl Report {
    pub fn new(game: &Game, nodes: Vec<NodeId>, profile: Profile) -> Option<Self> {
        if nodes.len() != game.plies() + 1 || !Saved::valid_nodes(&nodes) || !profile.valid() {
            return None;
        }
        let cursor = game.at_ply(0)?;
        let data = Saved {
            checkpoint_run: format!("{:032x}", fastrand::u128(..)),
            method: METHOD,
            profile,
            nodes,
            root: cursor.fen(),
            played: game.uci_line(),
            samples: vec![],
        };
        Some(Self {
            data,
            cursor,
            stats: Default::default(),
            rows: vec![],
            pending: None,
        })
    }
    pub fn decode(game: &Game, nodes: &[NodeId], json: &str) -> Option<Self> {
        if json.len() > MAX_BYTES {
            return None;
        }
        let data: Saved = serde_json::from_str(json).ok()?;
        if data.method != METHOD || !data.matches(game, nodes) || data.samples.len() > nodes.len() {
            return None;
        }
        let mut report = Self::new(game, data.nodes, data.profile)?;
        if !data.checkpoint_run.is_empty() {
            report.data.checkpoint_run = data.checkpoint_run;
        }
        for sample in data.samples {
            report.append(sample)?;
        }
        Some(report)
    }
    pub fn terminal(&self) -> Option<Sample> {
        Sample::terminal(
            &self.cursor,
            self.data.samples.len() == self.data.played.len(),
        )
    }

    pub fn append(&mut self, sample: Sample) -> Option<()> {
        let i = self.data.samples.len();
        if self.data.complete()
            || !sample.valid(
                &self.cursor,
                self.data.limit(),
                self.data.profile.multipv,
                i == self.data.played.len(),
            )
        {
            return None;
        }
        // One sample serves the previous move's actual continuation and
        // the next move's best line. A cancelled request never creates a row.
        let next = if let Some(token) = self.data.played.get(i) {
            let fen = self.cursor.fen();
            let white = self.cursor.white_turn();
            let forced = chess(&self.cursor)?.legal_moves().len() == 1;
            let san = self.cursor.record_pgn(token)?;
            Some(Decision {
                fen,
                white,
                forced,
                san,
                grade: None,
            })
        } else {
            None
        };
        if let Some(mut row) = self.pending.take() {
            let prev = &self.data.samples[i - 1];
            let best = row.forced || prev.best == self.data.played[i - 1];
            row.grade = Grade::compare(prev.score, sample.score, row.white, best);
            self.stats[usize::from(!row.white)].record(row.grade);
            self.rows.push(row);
        }
        self.pending = next;
        self.data.samples.push(sample);
        Some(())
    }

    pub fn puzzle(&self, i: usize) -> Option<(NodeId, String, Vec<String>)> {
        let row = self.rows.get(i)?;
        if !row.mistake() {
            return None;
        }
        let line = &self.data.samples.get(i)?.main()?.moves;
        if line.first() == self.data.played.get(i) {
            return None;
        }
        let mut g = Game::from_fen(&row.fen).ok()?;
        for m in line.iter().take(5) {
            if g.record_notation(m).is_none() {
                break;
            }
        }
        let mut solution = g.uci_line();
        if solution.len().is_multiple_of(2) {
            solution.pop();
        }
        (!solution.is_empty()).then(|| (self.data.nodes[i], row.fen.clone(), solution))
    }
}
