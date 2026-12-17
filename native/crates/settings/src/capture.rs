use crate::model::Invalid;

/// The selected window handle and all frame data are session-only. An imported
/// preference may require a new selection, but may never initiate a capture.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CaptureSettings {
    pub source: String,
    pub display: String,
    pub trust: String,
    pub interval_ms: u16,
    pub threshold: u8,
    pub remember_region: bool,
    pub region: String,
    pub calibration: String,
}
impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            source: "monitor".into(),
            display: "auto".into(),
            trust: "balanced".into(),
            interval_ms: 130,
            threshold: 70,
            remember_region: false,
            region: String::new(),
            calibration: String::new(),
        }
    }
}
impl CaptureSettings {
    pub(crate) fn validate(&self) -> Result<(), Invalid> {
        let error = |key, reason| Invalid::new("capture", key, reason);
        if !matches!(
            self.source.as_str(),
            "monitor" | "area" | "window" | "image" | "recording"
        ) {
            return Err(error("source", "unknown source"));
        }
        if self.display != "auto"
            && !self
                .display
                .strip_prefix("monitor:")
                .is_some_and(|s| s.parse::<u64>().is_ok())
        {
            return Err(error("display", "expected auto or monitor:<id>"));
        }
        if !matches!(self.trust.as_str(), "strict" | "balanced" | "manual") {
            return Err(error("trust", "unknown mode"));
        }
        if !(40..=2000).contains(&self.interval_ms) {
            return Err(error("interval_ms", "40..2000"));
        }
        if !(40..=99).contains(&self.threshold) {
            return Err(error("threshold", "40..99"));
        }
        if !self.calibration.is_empty()
            && (self.calibration.len() > 64
                || !self
                    .calibration
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        {
            return Err(error("calibration", "invalid id"));
        }
        if !self.region.is_empty() {
            let parts = self.region.split(',').collect::<Vec<_>>();
            if parts.len() != 9
                || !parts[0]
                    .strip_prefix("monitor:")
                    .is_some_and(|s| s.parse::<u64>().is_ok())
                || parts[1..].iter().any(|s| s.parse::<i32>().is_err())
            {
                return Err(error(
                    "region",
                    "expected display,x,y,width,height,scale,left,top,side",
                ));
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_automatic_screen_access_or_imported_window_handles() {
        let mut p = CaptureSettings::default();
        assert_eq!(p.source, "monitor");
        assert!(!p.remember_region);
        assert!(p.validate().is_ok());
        p.display = "window:123".into();
        assert!(p.validate().is_err());
        p.display = "monitor:2".into();
        p.region = "monitor:2,-1920,0,1920,1080,100,2,2,544".into();
        assert!(p.validate().is_ok());
        p.calibration = "../secret".into();
        assert!(p.validate().is_err());
    }
}
