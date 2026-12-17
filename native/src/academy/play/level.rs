use gazchess_engine::{Capabilities, Config, Strength};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Level {
    Beginner,
    Casual,
    #[default]
    Intermediate,
    Advanced,
    Expert,
    Maximum,
    Custom,
}
impl Level {
    pub const ALL: [Self; 7] = [
        Self::Beginner,
        Self::Casual,
        Self::Intermediate,
        Self::Advanced,
        Self::Expert,
        Self::Maximum,
        Self::Custom,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Beginner => "beginner",
            Self::Casual => "casual",
            Self::Intermediate => "intermediate",
            Self::Advanced => "advanced",
            Self::Expert => "expert",
            Self::Maximum => "maximum",
            Self::Custom => "custom",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Range {
    Elo(u32, u32),
    Skill(u32, u32),
    Depth,
}
impl Range {
    pub fn for_engine(caps: Option<&Capabilities>) -> Self {
        if let Some((lo, hi)) = caps.and_then(Capabilities::elo_range) {
            Self::Elo(lo, hi)
        } else if let Some((lo, hi)) = caps.and_then(|c| c.range("Skill Level")) {
            Self::Skill(lo, hi)
        } else {
            Self::Depth
        }
    }
    pub fn bounds(self) -> (u32, u32) {
        match self {
            Self::Elo(lo, hi) | Self::Skill(lo, hi) => (lo, hi),
            Self::Depth => (1, 32),
        }
    }
    pub fn value(self, level: Level, custom: Option<u32>) -> Option<u32> {
        let (lo, hi) = self.bounds();
        let rank = match level {
            Level::Maximum => return None,
            Level::Custom => return Some(custom.unwrap_or(lo + (hi - lo) / 2).clamp(lo, hi)),
            Level::Beginner => 0u64,
            Level::Casual => 1,
            Level::Intermediate => 2,
            Level::Advanced => 3,
            Level::Expert => 4,
        };
        if self == Self::Depth {
            return Some([1, 3, 5, 8, 12][rank as usize]);
        }
        Some(lo + (u64::from(hi - lo) * rank / 4) as u32)
    }
    pub fn configure(self, level: Level, custom: Option<u32>, options: &mut Config) -> Strength {
        let Some(value) = self.value(level, custom) else {
            return Strength::Maximum;
        };
        match self {
            Self::Elo(_, _) => Strength::Elo(value),
            Self::Skill(_, _) => Strength::Skill(value),
            Self::Depth => {
                options.depth = Some(value);
                Strength::Maximum
            }
        }
    }
}
