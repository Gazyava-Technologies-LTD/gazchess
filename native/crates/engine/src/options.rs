use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// An opponent limit is scoped to one game. Analysis and benchmarks never
/// inherit an opponent's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Strength {
    #[default]
    Maximum,
    Elo(u32),
    Skill(u32),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub path: Option<PathBuf>,
    pub expected_sha256: Option<String>,
    pub weights: Option<PathBuf>,
    pub threads: u32,
    pub hash_mb: u32,
    pub multipv: u32,
    pub depth: Option<u32>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            path: None,
            expected_sha256: None,
            weights: None,
            threads: 1,
            hash_mb: 64,
            multipv: 1,
            depth: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub name: String,
    pub options: Vec<UciOption>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UciOption {
    pub name: String,
    pub kind: String,
    pub default: Option<String>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub choices: Vec<String>,
}

impl Capabilities {
    pub fn elo_range(&self) -> Option<(u32, u32)> {
        self.option("UCI_LimitStrength")
            .filter(|o| o.kind == "check")?;
        self.range("UCI_Elo")
    }

    pub(super) fn set_strength(&self, strength: Strength) -> Result<String, String> {
        let (option, value, range) = match strength {
            Strength::Maximum => return Ok(String::new()),
            Strength::Elo(value) => ("UCI_Elo", value, self.elo_range()),
            Strength::Skill(value) => ("Skill Level", value, self.range("Skill Level")),
        };
        let (lo, hi) = range.ok_or_else(|| format!("UCI startup · {option} not supported"))?;
        let mut commands = String::new();
        if matches!(strength, Strength::Elo(_)) {
            let name = &self.option("UCI_LimitStrength").unwrap().name;
            commands.push_str(&format!("setoption name {name} value true\n"));
        }
        let name = &self.option(option).unwrap().name;
        commands.push_str(&format!(
            "setoption name {name} value {}\n",
            value.clamp(lo, hi)
        ));
        Ok(commands)
    }

    pub fn option(&self, name: &str) -> Option<&UciOption> {
        self.options
            .iter()
            .find(|o| o.name.eq_ignore_ascii_case(name))
    }

    pub fn supports(&self, name: &str) -> bool {
        self.option(name).is_some()
    }

    /// Intersect a spin option with the unsigned range used by analysis profiles.
    pub fn range(&self, name: &str) -> Option<(u32, u32)> {
        let o = self.option(name)?;
        let lo = o.min?.max(0);
        let hi = o.max?.min(i64::from(u32::MAX));
        (o.kind == "spin" && lo <= hi).then_some((lo as u32, hi as u32))
    }
}

impl UciOption {
    pub(super) fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_ascii_whitespace();
        if words.next()? != "option" || words.next()? != "name" {
            return None;
        }
        let name = words
            .by_ref()
            .take_while(|&word| word != "type")
            .collect::<Vec<_>>()
            .join(" ");
        if name.is_empty() || name.len() > 256 {
            return None;
        }
        let mut option = Self {
            name,
            kind: words.next()?.to_ascii_lowercase(),
            ..Default::default()
        };
        let mut words = words.peekable();
        while let Some(key) = words.next() {
            match key {
                "min" => option.min = words.next()?.parse().ok(),
                "max" => option.max = words.next()?.parse().ok(),
                "default" | "var" => {
                    let mut value = Vec::new();
                    while let Some(&next) = words.peek() {
                        if (option.kind == "combo" && next == "var")
                            || (option.kind == "spin" && matches!(next, "min" | "max"))
                        {
                            break;
                        }
                        value.push(next);
                        words.next();
                    }
                    if key == "default" {
                        option.default = Some(value.join(" "));
                    } else {
                        option.choices.push(value.join(" "));
                    }
                }
                _ => {}
            }
        }
        Some(option)
    }
}
