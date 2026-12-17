//! Stable move trees shared by Replay, Studio and the offline library.
//! Node IDs refer to one document. The first child is the main continuation.
//! Read, parse, validate and serialize imported documents off the UI thread.
mod exchange;
mod parse;
mod scan;

pub use parse::parse;
pub use scan::scan;

use gazchess_game::Game;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt};

pub type NodeId = u32;
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_MOVES: usize = 8192;
pub const MAX_GAMES: usize = 10_000;
pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 32;
const MAX_TAGS: usize = 256;
const MAX_TAG_BYTES: usize = 4096;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub san: String,
    pub uci: String,
    pub before: Vec<String>,
    pub after: Vec<String>,
    pub nags: Vec<u8>,
}

impl Node {
    /// Preserve all clock annotations in the comments, even when a client
    /// only wants to display the first one.
    pub fn clock(&self) -> Option<&str> {
        self.after.iter().find_map(|s| {
            let time = s.split_once("[%clk ")?.1.split_once(']')?.0.trim();
            (!time.is_empty()).then_some(time)
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    pub tags: BTreeMap<String, String>,
    pub root_fen: String,
    pub result: String,
    /// Node zero holds the starting position. Never reuse IDs on promotion.
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Large,
    Illegal { ply: usize, san: String },
    Io,
    Cancelled,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Illegal { ply, san } => write!(f, "PGN {ply} · {san}"),
            _ => write!(f, "PGN {self:?}"),
        }
    }
}
impl std::error::Error for Error {}

fn outcome(game: &Game) -> &'static str {
    if game.is_checkmate() {
        if game.white_turn() { "0-1" } else { "1-0" }
    } else if game.outcome().is_some() {
        "1/2-1/2"
    } else {
        "*"
    }
}

fn illegal(game: &Game, san: &str) -> Error {
    Error::Illegal {
        ply: game.plies() + 1,
        san: san.chars().take(64).collect(),
    }
}

impl Default for Document {
    fn default() -> Self {
        let mut doc = Self::empty();
        doc.sync_tags();
        doc
    }
}
impl Document {
    fn empty() -> Self {
        Self {
            tags: BTreeMap::new(),
            root_fen: Game::default().fen(),
            result: "*".into(),
            nodes: vec![Node::default()],
        }
    }

    pub fn from_game(game: &Game, result: Option<&str>) -> Self {
        let start = game.at_ply(0).expect("a game has an initial position");
        let mut d = Self {
            root_fen: start.pgn_fen(),
            result: result.unwrap_or_else(|| outcome(game)).to_owned(),
            ..Self::empty()
        };
        // Notation includes the move number for White and for a black start.
        for (uci, text) in game.uci_line().into_iter().zip(game.notation()) {
            let san = text.rsplit(['.', '…']).next().unwrap_or(&text).to_owned();
            d.push(d.nodes.len() as NodeId - 1, uci, san, vec![]);
        }
        d.sync_tags();
        d
    }

    fn push(&mut self, parent: NodeId, uci: String, san: String, before: Vec<String>) -> NodeId {
        let id = self.nodes.len() as NodeId;
        self.nodes.push(Node {
            parent: Some(parent),
            uci,
            san,
            before,
            ..Node::default()
        });
        self.nodes[parent as usize].children.push(id);
        id
    }

    /// The starting position and every move up to and including id.
    pub fn line(&self, mut id: NodeId) -> Vec<NodeId> {
        let mut path = Vec::new();
        while path.len() < self.nodes.len() {
            let Some(node) = self.nodes.get(id as usize) else {
                break;
            };
            path.push(id);
            if id == 0 {
                path.reverse();
                return path;
            }
            let Some(parent) = node.parent else {
                break;
            };
            id = parent;
        }
        vec![]
    }
    pub fn mainline(&self) -> Vec<NodeId> {
        let mut path = Vec::new();
        let mut id = 0;
        while path.len() < self.nodes.len() {
            let Some(node) = self.nodes.get(id as usize) else {
                return vec![];
            };
            path.push(id);
            let Some(&next) = node.children.first() else {
                return path;
            };
            id = next;
        }
        vec![]
    }

    pub fn game(&self, id: NodeId) -> Result<Game, Error> {
        let path = self.line(id);
        if path.is_empty() {
            return Err(Error::Invalid);
        }
        let mut game = Game::from_fen(&self.root_fen).map_err(|_| Error::Invalid)?;
        for &idx in path.iter().skip(1) {
            replay(&mut game, &self.nodes[idx as usize])?;
        }
        Ok(game)
    }

    pub fn append(&mut self, parent: NodeId, uci: &str) -> Result<NodeId, Error> {
        let mut g = self.game(parent)?;
        let san = g.record_pgn(uci).ok_or_else(|| illegal(&g, uci))?;
        let uci = g.last_uci().ok_or(Error::Invalid)?;
        for &idx in &self.nodes[parent as usize].children {
            if self.nodes.get(idx as usize).ok_or(Error::Invalid)?.uci == uci {
                return Ok(idx);
            }
        }
        if self.nodes.len() > MAX_MOVES {
            return Err(Error::Large);
        }
        if self.mainline().last() == Some(&parent) {
            self.result = outcome(&g).into();
            self.sync_tags();
        }
        Ok(self.push(parent, uci, san, vec![]))
    }

    /// Promote every ancestor of id without renumbering nodes or removing
    /// sibling variations. A result belonging to another line is discarded.
    pub fn promote(&mut self, id: NodeId) -> Result<(), Error> {
        let path = self.line(id);
        if path.is_empty() {
            return Err(Error::Invalid);
        }
        let mut changes = Vec::new();
        for pair in path.windows(2) {
            let list = &self.nodes[pair[0] as usize].children;
            let index = list
                .iter()
                .position(|&n| n == pair[1])
                .ok_or(Error::Invalid)?;
            if index > 0 {
                changes.push((pair[0], index));
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        let mut tip = id;
        for _ in 0..self.nodes.len() {
            let node = self.nodes.get(tip as usize).ok_or(Error::Invalid)?;
            let Some(&next) = node.children.first() else {
                let game = self.game(tip)?;
                for (parent, index) in changes {
                    self.nodes[parent as usize].children[..=index].rotate_right(1);
                }
                self.result = outcome(&game).into();
                self.sync_tags();
                return Ok(());
            };
            tip = next;
        }
        Err(Error::Invalid)
    }

    /// Validate every stored edge and replay every legal move exactly once.
    /// The explicit traversal stack also tolerates very long main lines.
    pub fn validate(&self) -> Result<(), Error> {
        self.validate_text()?;
        let mut game = Game::from_fen(&self.root_fen).map_err(|_| Error::Invalid)?;
        let root = self.nodes.first().ok_or(Error::Invalid)?;
        if root.parent.is_some()
            || !root.san.is_empty()
            || !root.uci.is_empty()
            || !root.nags.is_empty()
        {
            return Err(Error::Invalid);
        }
        let mut seen = vec![false; self.nodes.len()];
        let mut stack = vec![(0u32, 0usize, 0usize)];
        seen[0] = true;
        while let Some((id, i, depth)) = stack.pop() {
            let node = &self.nodes[id as usize];
            if let Some(&child) = node.children.get(i) {
                let next = self.nodes.get(child as usize).ok_or(Error::Invalid)?;
                if seen[child as usize] || next.parent != Some(id) {
                    return Err(Error::Invalid);
                }
                let nested = depth + usize::from(i > 0);
                if nested > MAX_DEPTH {
                    return Err(Error::Large);
                }
                replay(&mut game, next)?;
                seen[child as usize] = true;
                stack.push((id, i + 1, depth));
                stack.push((child, 0, nested));
            } else {
                if node.children.is_empty() && depth == 0 {
                    validate_result(&game, &self.result)?;
                }
                if id != 0 {
                    game.undo();
                }
            }
        }
        if seen.contains(&false) {
            return Err(Error::Invalid);
        }
        if self.to_pgn().len() > MAX_BYTES {
            return Err(Error::Large);
        }
        Ok(())
    }
}

fn replay(game: &mut Game, node: &Node) -> Result<(), Error> {
    let Some(san) = game.record_pgn(&node.uci) else {
        return Err(illegal(game, &node.san));
    };
    if san != node.san || game.last_uci().as_deref() != Some(&node.uci) {
        return Err(Error::Illegal {
            ply: game.plies(),
            san: node.san.chars().take(64).collect(),
        });
    }
    Ok(())
}

fn validate_result(game: &Game, result: &str) -> Result<(), Error> {
    if !matches!(result, "1-0" | "0-1" | "1/2-1/2" | "*") {
        return Err(Error::Invalid);
    }
    if game.is_checkmate() && result != outcome(game) {
        return Err(Error::Invalid);
    }
    if game.automatic_draw() && result != "1/2-1/2" {
        return Err(Error::Invalid);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
