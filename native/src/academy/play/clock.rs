use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Control {
    #[default]
    Unlimited,
    Preset(u32, u32),
    Custom,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Clock {
    remaining: [Duration; 2],
    increment: Duration,
    running: Option<(bool, Instant)>,
}

impl Clock {
    pub fn new(rule: Control, custom: (u32, u32), white: bool, now: Instant) -> Self {
        let (seconds, increment) = match rule {
            Control::Unlimited => return Self::default(),
            Control::Preset(minutes, increment) => (60 * minutes, increment),
            Control::Custom => custom,
        };
        Self {
            remaining: [Duration::from_secs(u64::from(seconds)); 2],
            increment: Duration::from_secs(u64::from(increment)),
            running: Some((white, now)),
        }
    }

    pub fn limited(self) -> bool {
        self.running.is_some() || !self.remaining.iter().all(Duration::is_zero)
    }

    pub fn left(self, white: bool, now: Instant) -> Duration {
        let value = self.remaining[usize::from(!white)];
        if let Some((turn, since)) = self.running
            && turn == white
        {
            value.saturating_sub(now.saturating_duration_since(since))
        } else {
            value
        }
    }

    pub fn expired(self, now: Instant) -> Option<bool> {
        self.running
            .and_then(|(turn, _)| self.left(turn, now).is_zero().then_some(turn))
    }

    // Only a validated move reaches this point, before the flag falls.
    pub fn switch(&mut self, now: Instant) {
        if let Some((turn, _)) = self.running {
            self.remaining[usize::from(!turn)] = self.left(turn, now) + self.increment;
            self.running = Some((!turn, now));
        }
    }

    pub fn stop(&mut self, now: Instant) {
        if let Some((turn, _)) = self.running {
            self.remaining[usize::from(!turn)] = self.left(turn, now);
            self.running = None;
        }
    }

    pub fn restore(&mut self, now: Instant) {
        if let Some((_, since)) = &mut self.running {
            *since = now;
        }
    }

    pub fn display_tick(self, now: Instant) -> u128 {
        self.running.map_or(0, |(turn, _)| {
            let time = self.left(turn, now);
            time.as_nanos().div_ceil(if time < Duration::from_secs(10) {
                100_000_000
            } else {
                1_000_000_000
            })
        })
    }
}

pub(super) fn display(time: Duration) -> String {
    let tenths = time.as_nanos().div_ceil(100_000_000);
    if tenths < 100 {
        format!("00:{:02}.{}", tenths / 10, tenths % 10)
    } else {
        let seconds = tenths.div_ceil(10);
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}
