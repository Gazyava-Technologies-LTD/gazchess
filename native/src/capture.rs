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
    sync::mpsc::{self, Receiver, Sender},
    thread,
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
    events: Receiver<Event>,
    _cancel: Sender<()>,
}
impl Capture {
    pub fn start(monitor: Monitor, mode: Mode, config: Config) -> Self {
        let (tx, events) = mpsc::channel();
        let (cancel, rx) = mpsc::channel();
        thread::spawn(move || {
            if let Err(message) = watch(monitor, mode, config, &tx, rx) {
                let _ = tx.send(Event::Failed(message));
            }
        });
        Self {
            monitor,
            events,
            _cancel: cancel,
        }
    }
    pub fn poll(&self) -> Option<Event> {
        match self.events.try_recv() {
            Ok(event) => Some(event),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Event::Failed("Захват завершён".into())),
        }
    }
}

fn watch(
    monitor: Monitor,
    mode: Mode,
    config: Config,
    tx: &Sender<Event>,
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
                let _ = tx.send(Event::Lost("sources.covered".into()));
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
                let _ = tx.send(Event::Lost("Нет новых кадров. Жду доску.".into()));
                missed = true;
                previous = None;
                confirmed = None;
            }
            continue;
        };
        last_frame = Instant::now();
        if matches!(mode, Mode::Preview) {
            monitor.mask_widget(&mut data);
            let _ = tx.send(Event::Preview(monitor, data));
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
                let _ = tx.send(Event::Lost("Кадр меняется. Жду неподвижную доску.".into()));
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
        if tx.send(event).is_err() {
            break;
        }
    }
    Ok(())
}
