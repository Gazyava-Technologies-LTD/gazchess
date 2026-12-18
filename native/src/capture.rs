use crate::{
    frames::{Region, Stream},
    platform::Monitor,
};
use gazchess_vision::{Calibration, Reading, Recognizer, locate, stable};

pub struct Config {
    pub reference: [char; 64],
    pub threshold: u8,
    pub interval: u16,
    pub profile: Option<Calibration>,
}
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, LazyLock, Mutex,
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub enum Mode {
    Auto,
    Preview,
    Area(Region),
}
pub enum Event {
    Preview(Monitor, Vec<u8>),
    Position(Region, Box<Reading>, Duration),
    Lost(String),
    Failed(String),
}
pub struct Capture {
    pub monitor: Monitor,
    events: Arc<Mutex<Events>>,
    _cancel: Sender<()>,
}

#[derive(Default)]
struct Events {
    problem: Option<Event>,
    observations: VecDeque<Event>,
}

impl Events {
    fn push(&mut self, event: Event) {
        match event {
            Event::Lost(_) | Event::Failed(_) => {
                self.observations.clear();
                self.problem = Some(event);
            }
            Event::Position(..) | Event::Preview(..) => {
                if self
                    .observations
                    .back()
                    .is_some_and(|last| match (last, &event) {
                        (Event::Position(a, r, _), Event::Position(b, s, _)) => {
                            a == b
                                && r.pieces == s.pieces
                                && r.flipped == s.flipped
                                && r.uncertain == s.uncertain
                                && r.marked == s.marked
                                && r.confidence == s.confidence
                                && r.backend == s.backend
                        }
                        (Event::Preview(a, pixels), Event::Preview(b, next)) => {
                            a.number == b.number
                                && a.origin() == b.origin()
                                && a.width() == b.width()
                                && a.height() == b.height()
                                && pixels == next
                        }
                        _ => false,
                    })
                {
                    return;
                }
                if self.observations.len() == 16 {
                    self.observations.pop_front();
                }
                self.observations.push_back(event);
            }
        }
    }

    fn pop(&mut self) -> Option<Event> {
        self.problem
            .take()
            .or_else(|| self.observations.pop_front())
    }
}

type Job = Box<dyn FnOnce() + Send>;

struct Coordinator {
    next: Arc<Mutex<Option<Job>>>,
    wake: SyncSender<()>,
}

impl Coordinator {
    fn new() -> (Self, JoinHandle<()>) {
        let next = Arc::new(Mutex::new(None::<Job>));
        let pending = next.clone();
        let (wake, requests) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            while requests.recv().is_ok() {
                let job = pending.lock().unwrap().take();
                if let Some(job) = job {
                    job();
                }
            }
        });
        (Self { next, wake }, worker)
    }

    fn submit(&self, cancel: Receiver<()>, job: impl FnOnce(Receiver<()>) + Send + 'static) {
        let run = Box::new(move || {
            if matches!(cancel.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                job(cancel);
            }
        });
        let replaced = self.next.lock().unwrap().replace(run);
        let _ = self.wake.try_send(());
        drop(replaced);
    }
}

static CAPTURE: LazyLock<Coordinator> = LazyLock::new(|| Coordinator::new().0);

pub(crate) fn with_stream<T>(run: impl FnOnce() -> T) -> T {
    // A snapshot can be requested while the live backend is still closing.
    static STREAM: Mutex<()> = Mutex::new(());
    let _stream = STREAM
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    run()
}

impl Capture {
    pub fn start(monitor: Monitor, mode: Mode, config: Config) -> Self {
        let events = Arc::new(Mutex::new(Events::default()));
        let mailbox = events.clone();
        let (cancel, rx) = mpsc::channel();
        CAPTURE.submit(rx, move |rx| {
            let report = |event| mailbox.lock().unwrap().push(event);
            let result = catch_unwind(AssertUnwindSafe(|| {
                with_stream(|| {
                    if !matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                        return Ok(());
                    }
                    watch(monitor, mode, config, &report, rx)
                })
            }))
            .unwrap_or_else(|_| Err("Захват завершён".into()));
            if let Err(message) = result {
                report(Event::Failed(message));
            }
        });
        Self {
            monitor,
            events,
            _cancel: cancel,
        }
    }
    pub fn poll(&self) -> Option<Event> {
        self.events.lock().unwrap().pop()
    }

    pub(crate) fn has_problem(&self) -> bool {
        self.events.lock().unwrap().problem.is_some()
    }
}

fn watch(
    monitor: Monitor,
    mode: Mode,
    config: Config,
    report: &impl Fn(Event),
    cancel: Receiver<()>,
) -> Result<(), String> {
    monitor.validate()?;
    let mut stream =
        Stream::start(monitor).map_err(|e| format!("Не удалось запустить захват. {e}"))?;
    let monitor = stream.monitor();
    let mut region = if let Mode::Area(area) = mode {
        Some(area)
    } else {
        None
    };
    let mut recognizer = None;
    let mut profile = config.profile;
    let mut previous: Option<Vec<u8>> = None;
    let mut confirmed = None::<Vec<u8>>;
    let mut last_frame = Instant::now();
    let mut started = Instant::now();
    let mut missed = false;
    let mut interval = 60;
    // Dropping the owner disconnects cancel and wakes the worker immediately.
    while let Err(mpsc::RecvTimeoutError::Timeout) =
        cancel.recv_timeout(Duration::from_millis(interval))
    {
        if region.is_some_and(|r| stream.covered(r)) {
            if !missed {
                report(Event::Lost("sources.covered".into()));
                missed = true;
            }
            previous = None;
            confirmed = None;
            last_frame = Instant::now();
            continue;
        }
        let Some(mut data) = stream
            .next(region)
            .map_err(|e| format!("Захват прерван. {e}"))?
        else {
            if last_frame.elapsed() > Duration::from_secs(5) {
                return Err("Нет кадров с экрана. Повтори поиск.".into());
            }
            if !missed && last_frame.elapsed() > Duration::from_millis(700) {
                report(Event::Lost("Нет новых кадров. Жду доску.".into()));
                missed = true;
                previous = None;
                confirmed = None;
            }
            continue;
        };
        last_frame = Instant::now();
        if matches!(mode, Mode::Preview) {
            monitor.mask_widget(&mut data);
            report(Event::Preview(monitor, data));
            break;
        }
        let Some(area) = region else {
            monitor.mask_widget(&mut data);
            match locate(&data, monitor.width(), monitor.height()) {
                Ok((x, y, side)) => {
                    region = Some(Region { x, y, side });
                    started = Instant::now();
                }
                Err(reason) if started.elapsed() > Duration::from_millis(900) => {
                    return Err(reason);
                }
                Err(_) => {}
            }
            continue;
        };
        interval = u64::from(config.interval);
        if let Some(ref last) = confirmed
            && stable(last, &data, area.side)
        {
            previous = None;
            continue;
        }
        if !previous
            .as_ref()
            .is_some_and(|prev| stable(prev, &data, area.side))
        {
            if previous.is_none() {
                started = Instant::now();
            }
            if !missed && started.elapsed() > Duration::from_millis(700) {
                report(Event::Lost("Кадр меняется. Жду неподвижную доску.".into()));
                missed = true;
                confirmed = None;
            }
            previous = Some(data);
            continue;
        }
        previous = None;
        if recognizer.is_none() {
            let mut reader = Recognizer::new()?;
            reader.set_reference(config.reference);
            reader.configure(config.threshold, profile.take());
            recognizer = Some(reader);
        }
        let reading_at = Instant::now();
        let result = recognizer.as_mut().unwrap().read(&data, area.side);
        confirmed = Some(data);
        let event = match result {
            Ok(reading) => {
                missed = false;
                Event::Position(area, Box::new(reading), reading_at.elapsed())
            }
            Err(reason) => {
                missed = true;
                Event::Lost(reason)
            }
        };
        report(event);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    #[test]
    fn restart_waits_for_stream_cleanup_without_blocking_submitter() {
        let (coordinator, worker) = Coordinator::new();
        let active = Arc::new(AtomicUsize::new(0));
        let (events, observed) = mpsc::channel();
        let (release, cleanup) = mpsc::channel();
        let (first, cancel) = mpsc::channel();
        coordinator.submit(cancel, {
            let (events, active) = (events.clone(), active.clone());
            move |cancel| {
                assert_eq!(active.fetch_add(1, SeqCst), 0);
                events.send("opened first").unwrap();
                assert!(cancel.recv().is_err());
                events.send("closing first").unwrap();
                cleanup.recv().unwrap();
                assert_eq!(active.fetch_sub(1, SeqCst), 1);
            }
        });
        let next_event = || observed.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(next_event(), "opened first");
        drop(first);
        assert_eq!(next_event(), "closing first");
        for _ in 0..1000 {
            let (stopped, cancel) = mpsc::channel();
            coordinator.submit(cancel, |_| panic!("superseded capture opened"));
            drop(stopped);
        }
        let (last, cancel) = mpsc::channel();
        let final_active = active.clone();
        coordinator.submit(cancel, move |cancel| {
            events.send("starting last").unwrap();
            assert_eq!(final_active.fetch_add(1, SeqCst), 0);
            events.send("opened last").unwrap();
            assert!(cancel.recv().is_err());
            assert_eq!(final_active.fetch_sub(1, SeqCst), 1);
            events.send("closed last").unwrap();
        });
        assert!(matches!(
            observed.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        assert_eq!(active.load(SeqCst), 1);
        release.send(()).unwrap();
        assert_eq!(next_event(), "starting last");
        assert_eq!(next_event(), "opened last");
        drop(last);
        assert_eq!(next_event(), "closed last");
        drop(coordinator);
        worker.join().unwrap();
        assert_eq!(active.load(SeqCst), 0);
    }

    #[test]
    fn snapshot_waits_for_live_stream_cleanup() {
        let (live_open, live) = mpsc::channel();
        let (release, cleanup) = mpsc::channel();
        let (snapshot_open, snapshot) = mpsc::channel();
        thread::scope(|scope| {
            scope.spawn(move || {
                with_stream(|| {
                    live_open.send(()).unwrap();
                    cleanup.recv_timeout(Duration::from_secs(2)).unwrap();
                });
            });
            live.recv_timeout(Duration::from_secs(2)).unwrap();
            scope.spawn(move || with_stream(|| snapshot_open.send(()).unwrap()));
            let before_cleanup = snapshot.recv_timeout(Duration::from_millis(100));
            release.send(()).unwrap();
            assert!(matches!(
                before_cleanup,
                Err(mpsc::RecvTimeoutError::Timeout)
            ));
            snapshot.recv_timeout(Duration::from_secs(2)).unwrap();
        });
    }

    fn position(x: usize) -> Event {
        Event::Position(
            Region { x, y: 0, side: 640 },
            Box::new(Reading {
                pieces: ['.'; 64],
                flipped: false,
                uncertain: false,
                marked: vec![],
                confidence: None,
                backend: "test",
            }),
            Duration::ZERO,
        )
    }

    #[test]
    fn two_recognized_plies_reach_the_consumer_in_order() {
        let mut mailbox = Events::default();
        let mut game = gazchess_game::Game::default();
        for (from, to) in [(52, 36), (12, 28)] {
            assert!(game.play(from, to));
            let Event::Position(region, mut reading, elapsed) = position(0) else {
                unreachable!()
            };
            reading.pieces = game.pieces();
            mailbox.push(Event::Position(region, reading.clone(), elapsed));
            mailbox.push(Event::Position(region, reading, elapsed));
        }
        let mut expected = gazchess_game::Game::default();
        for (from, to) in [(52, 36), (12, 28)] {
            assert!(expected.play(from, to));
            let Some(Event::Position(_, reading, _)) = mailbox.pop() else {
                panic!("missing recognized ply")
            };
            assert_eq!(reading.pieces, expected.pieces());
        }
        assert!(mailbox.pop().is_none());
    }

    #[test]
    fn loss_and_failure_invalidate_backlog_before_recovered_positions() {
        let mut mailbox = Events::default();
        for x in 0..10_000 {
            mailbox.push(position(x));
        }
        for expected in 9_984..10_000 {
            assert!(
                matches!(mailbox.pop(), Some(Event::Position(region, ..)) if region.x == expected)
            );
        }
        assert!(mailbox.pop().is_none());
        for x in 0..10_000 {
            mailbox.push(position(x));
        }
        mailbox.push(Event::Lost("covered".into()));
        assert!(matches!(mailbox.pop(), Some(Event::Lost(_))));
        assert!(mailbox.pop().is_none());
        mailbox.push(Event::Lost("covered again".into()));
        mailbox.push(position(1));
        mailbox.push(position(2));
        assert!(matches!(mailbox.pop(), Some(Event::Lost(_))));
        assert!(matches!(
            mailbox.pop(),
            Some(Event::Position(Region { x: 1, .. }, ..))
        ));
        assert!(matches!(
            mailbox.pop(),
            Some(Event::Position(Region { x: 2, .. }, ..))
        ));
        mailbox.push(position(3));
        mailbox.push(Event::Failed("stream closed".into()));
        assert!(matches!(mailbox.pop(), Some(Event::Failed(_))));
        assert!(mailbox.pop().is_none());
    }
}
