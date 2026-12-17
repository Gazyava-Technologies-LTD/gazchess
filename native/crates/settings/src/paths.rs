use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
    pub state: PathBuf,
    pub portable: bool,
}

impl Paths {
    pub(crate) fn unified(root: PathBuf, portable: bool) -> Self {
        Self {
            config: root.clone(),
            cache: root.join("cache"),
            logs: root.join("logs"),
            state: root.join("state"),
            data: root,
            portable,
        }
    }

    #[cfg(any(test, target_os = "linux"))]
    fn xdg(home: &Path, env: impl Fn(&str) -> Option<PathBuf>) -> Self {
        let dir = |key, fallback: &str| {
            env(key)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(fallback))
                .join("gazchess")
        };
        let state = dir("XDG_STATE_HOME", ".local/state");
        Self {
            config: dir("XDG_CONFIG_HOME", ".config"),
            data: dir("XDG_DATA_HOME", ".local/share"),
            cache: dir("XDG_CACHE_HOME", ".cache"),
            logs: state.clone(),
            state,
            portable: false,
        }
    }

    pub(crate) fn discover(exe: &Path) -> Result<Self, String> {
        let portable = exe.with_file_name("data");
        if portable.try_exists().unwrap_or(true) {
            // An inaccessible portable root must not silently switch to a different profile.
            return Ok(Self::unified(portable, true));
        }
        #[cfg(windows)]
        {
            let local = env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(|| env::home_dir().map(|p| p.join("AppData/Local")))
                .ok_or("LOCALAPPDATA and user home are unavailable")?;
            Ok(Self::unified(local.join("GazChess"), false))
        }
        #[cfg(target_os = "linux")]
        {
            let home = env::home_dir().ok_or("HOME is unavailable")?;
            Ok(Self::xdg(&home, |k| env::var_os(k).map(PathBuf::from)))
        }
    }

    pub(crate) fn prepare(&self) -> Result<(), String> {
        for path in [
            &self.config,
            &self.state,
            &self.config.join("themes"),
            &self.data,
            &self.cache,
            &self.logs,
        ] {
            fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_separates_roots_and_ignores_relative_values() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let paths = Paths::xdg(home, |key| match key {
            "XDG_DATA_HOME" => Some(home.join("my data")),
            "XDG_CACHE_HOME" => Some("relative".into()),
            _ => None,
        });
        assert_eq!(paths.config, home.join(".config/gazchess"));
        assert_eq!(paths.data, home.join("my data/gazchess"));
        assert_eq!(paths.cache, home.join(".cache/gazchess"));
        assert_eq!(paths.logs, home.join(".local/state/gazchess"));
        assert!(!paths.portable);
    }

    #[test]
    fn portable_uses_executable_directory() {
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().join("Копия с пробелами");
        fs::create_dir_all(package.join("data")).unwrap();
        let paths = Paths::discover(&package.join("GazChess.exe")).unwrap();
        assert!(paths.portable);
        assert_eq!(paths.config, package.join("data"));
        assert_eq!(paths.logs, package.join("data/logs"));
        assert_eq!(paths.cache, package.join("data/cache"));
    }

    #[cfg(windows)]
    #[test]
    fn standard_profile_uses_local_app_data_without_opening_it() {
        let package = tempfile::tempdir().unwrap();
        let paths = Paths::discover(&package.path().join("GazChess.exe")).unwrap();
        let local = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap());
        assert_eq!(paths.config, local.join("GazChess"));
        assert!(!paths.portable);
    }
}
