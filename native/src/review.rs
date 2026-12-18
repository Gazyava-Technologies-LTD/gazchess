//! A review is an immutable line plus a prefix of finished UCI searches.
//! Switching lines, closing the library or pressing Cancel drops that worker.
//! The next run can reuse the prefix only for the exact same inputs.
mod panel;
mod report;
mod sample;
mod score;
#[cfg(test)]
mod tests;

use crate::{Game, power};
use gazchess_engine::{Config, Engine};
use gazchess_pgn::NodeId;
use gazchess_settings::Task;
use gpui::App;
use report::{Profile, Report, Saved};
use sample::Sample;
use score::{Category, Score};
use serde::Deserialize;
use std::time::{Duration, Instant};

const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(5);
const CHECKPOINT_SAMPLES: usize = 32;

pub(crate) struct Point {
    pub score: String,
    pub mate: bool,
    pub mistake: bool,
    pub category: Option<&'static str>,
}

pub(crate) fn saved_nodes(data: &str) -> Option<Vec<NodeId>> {
    #[derive(Deserialize)]
    struct Header {
        method: u16,
        nodes: Vec<NodeId>,
    }
    if data.len() > report::MAX_BYTES {
        return None;
    }
    let header: Header = serde_json::from_str(data).ok()?;
    (header.method == report::METHOD && Saved::valid_nodes(&header.nodes)).then_some(header.nodes)
}

#[derive(Default)]
pub(crate) struct Review {
    report: Option<Report>,
    engine: Option<Engine>,
    sequence: u64,
    selected: usize,
    filter: panel::Filter,
    page: usize,
    error: Option<&'static str>,
    dirty: bool,
    checkpointed: usize,
    next_checkpoint: Option<Instant>,
    pub(crate) fingerprint: Option<String>,
}

impl Review {
    pub(crate) fn start(&mut self, game: &Game, nodes: Vec<NodeId>, cx: &App) -> bool {
        let plan = power::plan(cx, Task::Review);
        if !plan.ready || power::hub(cx).series.is_some() {
            self.error = Some("unavailable");
            return false;
        }
        self.begin(game, nodes, Profile::from_plan(&plan, cx), plan.config())
    }

    fn begin(&mut self, game: &Game, nodes: Vec<NodeId>, profile: Profile, config: Config) -> bool {
        if self.busy() {
            return false;
        }
        if !self.resumable(game, &nodes, &profile) {
            let Some(report) = Report::new(game, nodes, profile) else {
                self.error = Some("no_line");
                return false;
            };
            self.replace(report);
        }
        self.error = None;
        self.engine = Some(Engine::configured(config));
        self.request();
        true
    }
    fn resumable(&self, game: &Game, nodes: &[NodeId], profile: &Profile) -> bool {
        self.report.as_ref().is_some_and(|r| {
            !r.data.complete() && &r.data.profile == profile && r.data.matches(game, nodes)
        })
    }

    fn request(&mut self) {
        let (Some(engine), Some(report)) = (&self.engine, &mut self.report) else {
            return;
        };
        if !report.data.complete() {
            if let Some(sample) = report.terminal() {
                if report.append(sample).is_none() {
                    self.error = Some("failed");
                }
            } else {
                self.sequence = self.sequence.wrapping_add(1);
                engine.search(self.sequence, report.cursor.fen(), report.data.profile.ms);
                return;
            }
        }
        self.cancel();
    }

    pub(crate) fn busy(&self) -> bool {
        self.engine.is_some()
    }
    pub(crate) fn complete(&self) -> bool {
        self.report.as_ref().is_some_and(|r| r.data.complete())
    }
    pub(crate) fn available(&self) -> bool {
        self.report.is_some()
    }
    pub(crate) fn cancel(&mut self) {
        if self.engine.take().is_some() {
            self.dirty = true;
        }
    }
    pub(crate) fn poll(&mut self) -> bool {
        let Some(answer) = self
            .engine
            .as_ref()
            .and_then(Engine::poll)
            .filter(|a| a.done && a.id == self.sequence)
        else {
            return self.dirty;
        };
        if !self.accept(&answer) {
            self.error = Some("failed");
            self.cancel();
        } else {
            self.request();
        }
        true
    }
    fn accept(&mut self, answer: &gazchess_engine::Analysis) -> bool {
        self.report.as_mut().is_some_and(|report| {
            Sample::read(&report.cursor, answer, report.data.limit())
                .and_then(|sample| report.append(sample))
                .is_some()
        })
    }

    pub(crate) fn take_saved(&mut self, now: Instant) -> Option<(Saved, bool)> {
        let final_checkpoint = std::mem::take(&mut self.dirty);
        let data = &self.report.as_ref()?.data;
        let count = data.samples.len();
        // Checkpoint growth limits the total work spent encoding overlapping prefixes.
        let stride = CHECKPOINT_SAMPLES.max(self.checkpointed / 4);
        if count == 0
            || (!final_checkpoint
                && (count.saturating_sub(self.checkpointed) < stride
                    || self.next_checkpoint.is_some_and(|deadline| now < deadline)))
        {
            return None;
        }
        self.checkpointed = count;
        self.next_checkpoint = Some(now + CHECKPOINT_INTERVAL);
        Some((data.clone(), final_checkpoint))
    }

    fn replace(&mut self, report: Report) {
        self.checkpointed = report.data.samples.len();
        self.next_checkpoint = Some(Instant::now() + CHECKPOINT_INTERVAL);
        self.report = Some(report);
        self.selected = 0;
        self.filter = panel::Filter::All;
        self.page = 0;
        self.error = None;
        self.dirty = false;
        self.fingerprint = None;
    }
    pub(crate) fn restore(&mut self, game: &Game, nodes: &[NodeId], data: &str) -> bool {
        if self.busy() {
            return false;
        }
        let Some(report) = Report::decode(game, nodes, data) else {
            return false;
        };
        self.replace(report);
        true
    }
    pub(crate) fn line_nodes(&self) -> &[NodeId] {
        self.report
            .as_ref()
            .map_or(&[], |r| r.data.nodes.as_slice())
    }
    pub(crate) fn matches(&self, nodes: &[NodeId]) -> bool {
        self.available() && self.line_nodes() == nodes
    }

    pub(crate) fn point(&self, ply: usize) -> Option<Point> {
        let report = self.report.as_ref()?;
        let score = report.data.samples.get(ply)?.score?;
        let category = ply
            .checked_sub(1)
            .and_then(|i| report.rows.get(i)?.grade.map(|g| g.kind));
        Some(Point {
            score: score.text(),
            mate: matches!(score, Score::Mate { .. }),
            mistake: category.is_some_and(Category::error),
            category: category.map(Category::key),
        })
    }

    pub(crate) fn select(&mut self, node: NodeId) {
        if let Some(i) = self.line_nodes().iter().position(|&id| id == node) {
            self.selected = i.saturating_sub(1);
            self.filter = panel::Filter::All;
            self.page = self.selected / panel::PAGE;
        }
    }
}
