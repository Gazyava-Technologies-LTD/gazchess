//! Match the contract used by native/release/notes.py. No link in a release
//! body is a download source and no asset supplies a local path.
use super::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(super) const API: &str =
    "https://api.github.com/repos/Gazyava-Technologies-LTD/gazchess/releases";
const BASE: &str = "https://github.com/Gazyava-Technologies-LTD/gazchess/releases";
pub(super) const SUMS: &str = "SHA256SUMS.txt";
pub(super) const MAX_SUMS: u64 = 64 * 1024;
const MAX_ARCHIVE: u64 = 512 * 1024 * 1024;
#[cfg(windows)]
const SYSTEM: &str = "windows";
#[cfg(target_os = "linux")]
const SYSTEM: &str = "linux";

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(super) struct Build {
    pub version: String,
    pub tag: String,
}

fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.');
    let mut output = [0; 3];
    for n in &mut output {
        let field = parts.next()?;
        *n = field.parse().ok()?;
        if n.to_string() != field {
            return None;
        }
    }
    parts.next().is_none().then_some(output)
}

fn hex_lower(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn nightly(tag: &str) -> Option<(&str, &str)> {
    let (date, sha) = tag.strip_prefix("nightly-")?.split_once('-')?;
    if !hex_lower(sha, 8) || date.len() != 8 || !date.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    time::Date::from_calendar_date(
        date[..4].parse().ok()?,
        time::Month::try_from(date[4..6].parse::<u8>().ok()?).ok()?,
        date[6..].parse().ok()?,
    )
    .ok()?;
    Some((date, sha))
}

impl Build {
    pub fn running() -> Self {
        let version = env!("CARGO_PKG_VERSION").to_string();
        let tag = if env!("GAZCHESS_CHANNEL") == "Nightly" {
            format!(
                "nightly-{}-{}",
                env!("GAZCHESS_DATE").replace('-', ""),
                env!("GAZCHESS_COMMIT")
            )
        } else {
            format!("v{version}")
        };
        Self { version, tag }
    }

    pub fn nightly(&self) -> bool {
        nightly(&self.tag).is_some()
    }

    pub fn valid(&self) -> bool {
        version(&self.version).is_some()
            && (self.tag == format!("v{}", self.version) || self.nightly())
    }

    pub fn title(&self) -> String {
        if self.nightly() {
            format!("v{} · {}", self.version, self.tag)
        } else {
            self.tag.clone()
        }
    }

    pub fn page(&self) -> String {
        format!("{BASE}/tag/{}", self.tag)
    }

    pub fn standard(&self, portable: bool) -> bool {
        !self.nightly() && !portable
    }

    pub fn newer_than(&self, other: &Self) -> bool {
        if !self.valid() || !other.valid() {
            return false;
        }
        match (nightly(&self.tag), nightly(&other.tag)) {
            (None, None) => version(&self.version) > version(&other.version),
            (Some((date, sha)), Some((old, id))) => date >= old && sha != id,
            // A channel switch can select an earlier version. The UI requires
            // an explicit confirmation showing both builds before installing.
            _ => true,
        }
    }

    pub fn name(&self, portable: bool) -> String {
        let edition = if self.nightly() {
            &self.tag
        } else if portable {
            "portable"
        } else {
            "standard"
        };
        let ext = match (self.standard(portable), cfg!(windows)) {
            (true, true) => "msi",
            (true, false) => "deb",
            (false, true) => "zip",
            (false, false) => "tar.gz",
        };
        format!("GazChess-v{}-{edition}-{SYSTEM}-x86_64.{ext}", self.version)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct Asset {
    pub name: String,
    pub size: u64,
    pub sha: String,
}

impl Asset {
    pub fn url(&self, build: &Build) -> String {
        format!("{BASE}/download/{}/{}", build.tag, self.name)
    }

    fn valid(&self, name: &str) -> bool {
        let limit = if name == SUMS { MAX_SUMS } else { MAX_ARCHIVE };
        self.name == name && (1..=limit).contains(&self.size) && hex_lower(&self.sha, 64)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(super) struct Release {
    pub build: Build,
    pub package: Asset,
    pub sums: Asset,
    pub changes: String,
}

impl Release {
    pub fn valid(&self, portable: bool) -> bool {
        self.build.valid()
            && self.package.valid(&self.build.name(portable))
            && self.sums.valid(SUMS)
            && self.changes.len() <= 65536
    }
}

#[derive(Deserialize)]
struct Remote {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct Entry {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Remote>,
}

impl Entry {
    fn build(&self) -> Result<Build> {
        let tag = self.tag_name.clone();
        let v = if self.prerelease {
            nightly(&tag).ok_or(Error::Metadata)?;
            let suffix = format!("-{tag}-");
            let mut versions = self.assets.iter().filter_map(|a| {
                let (v, ext) = a.name.strip_prefix("GazChess-v")?.split_once(&suffix)?;
                matches!(ext, "windows-x86_64.zip" | "linux-x86_64.tar.gz").then_some(v)
            });
            let first = versions.next().ok_or(Error::Unavailable)?;
            if versions.any(|v| v != first) {
                return Err(Error::Metadata);
            }
            first
        } else {
            tag.strip_prefix('v').ok_or(Error::Metadata)?
        };
        let build = Build {
            version: v.to_owned(),
            tag,
        };
        if self.draft || !build.valid() {
            return Err(Error::Metadata);
        }
        Ok(build)
    }

    fn asset(&self, build: &Build, name: &str) -> Result<Asset> {
        let mut matches = self.assets.iter().filter(|a| a.name == name);
        let remote = matches.next().ok_or(Error::Unavailable)?;
        let sha = remote
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .ok_or(Error::Metadata)?;
        let asset = Asset {
            name: name.into(),
            size: remote.size,
            sha: sha.into(),
        };
        if matches.next().is_some()
            || !asset.valid(name)
            || remote.state != "uploaded"
            || remote.browser_download_url != asset.url(build)
        {
            return Err(Error::Metadata);
        }
        Ok(asset)
    }

    fn release(&self, build: Build, portable: bool) -> Result<Release> {
        let package = self.asset(&build, &build.name(portable))?;
        let sums = self.asset(&build, SUMS)?;
        let body = self.body.as_deref().unwrap_or_default();
        let body = body
            .split_once("## Changelog")
            .map_or(body, |(_, changes)| changes);
        let changes = body
            .trim()
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .take(16_384)
            .collect::<String>();
        Ok(Release {
            build,
            package,
            sums,
            changes,
        })
    }
}

pub(super) fn latest(
    json: &[u8],
    want_nightly: bool,
    current: &Build,
    portable: bool,
) -> Result<Option<Release>> {
    let entry: Entry = if want_nightly {
        let entries: Vec<Entry> = serde_json::from_slice(json).map_err(|_| Error::Metadata)?;
        // GitHub returns newest first. For builds on the same UTC day the
        // hash is an identifier, not a sortable revision number.
        entries
            .into_iter()
            .filter(|r| !r.draft && r.prerelease && nightly(&r.tag_name).is_some())
            .min_by(|a, b| b.tag_name[..17].cmp(&a.tag_name[..17]))
            .ok_or(Error::Unavailable)?
    } else {
        serde_json::from_slice(json).map_err(|_| Error::Metadata)?
    };
    if entry.prerelease != want_nightly {
        return Err(Error::Metadata);
    }
    let build = entry.build()?;
    if !build.newer_than(current) {
        return Ok(None);
    }
    entry.release(build, portable).map(Some)
}

pub(super) fn exact(json: &[u8], build: &Build, portable: bool) -> Result<Release> {
    let entry: Entry = serde_json::from_slice(json).map_err(|_| Error::Metadata)?;
    if entry.build()? != *build {
        return Err(Error::Metadata);
    }
    entry.release(build.clone(), portable)
}

pub(super) fn verify_manifest(bytes: &[u8], package: &Asset) -> Result<()> {
    let mut names = BTreeSet::new();
    let mut matched = false;
    for line in std::str::from_utf8(bytes)
        .map_err(|_| Error::Integrity)?
        .lines()
    {
        let (sha, name) = line.split_once("  ").ok_or(Error::Integrity)?;
        if !hex_lower(sha, 64)
            || name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_'))
            || !names.insert(name)
        {
            return Err(Error::Integrity);
        }
        if name == package.name {
            matched = sha == package.sha;
        }
    }
    if !matched {
        return Err(Error::Integrity);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    fn build(tag: &str) -> Build {
        Build {
            version: tag.strip_prefix('v').unwrap_or("0.12.0").into(),
            tag: tag.into(),
        }
    }
    fn entry(tag: &str) -> Value {
        let id = build(tag);
        let mut files = vec![id.name(false), SUMS.into()];
        if !id.nightly() {
            files.push(id.name(true));
        }
        let assets = files
            .into_iter()
            .map(|name| {
                json!({"name":name,"size":12,"digest":format!("sha256:{}","e".repeat(64)),
        "state":"uploaded","browser_download_url":format!("{BASE}/download/{tag}/{name}")})
            })
            .collect::<Vec<_>>();
        json!({"tag_name":tag,"draft":false,"prerelease":id.nightly(),"assets":assets,"body":"## Download\nLinks\n## Changelog\n\nActual changes"})
    }
    #[test]
    fn stable_and_portable_are_distinct_and_sort_numerically() {
        let bytes = entry("v0.10.0").to_string();
        let latest_for = |old, mode| latest(bytes.as_bytes(), false, &build(old), mode).unwrap();
        let standard = latest_for("v0.9.9", false).unwrap();
        let portable = latest_for("v0.9.9", true).unwrap();
        assert_eq!(standard.changes, "Actual changes");
        assert_eq!(standard.build, portable.build);
        assert!(standard.package.name.contains("-standard-"));
        assert!(portable.package.name.contains("-portable-"));
        assert!(latest_for("v0.10.0", false).is_none());
        assert!(latest_for("v0.11.0", false).is_none());
        assert!(exact(bytes.as_bytes(), &build("v0.9.9"), false).is_err());
    }
    #[test]
    fn nightly_uses_tag_commit_and_utc_date() {
        let tag = "nightly-20280701-02aa34de";
        let mut draft = entry("nightly-20280702-00112233");
        draft["draft"] = json!(true);
        let data = json!([
            entry("v1.0.0"),
            draft,
            entry(tag),
            entry("nightly-20280701-ff112233"),
            entry("nightly-20280630-ff999999")
        ])
        .to_string();
        let choose = |id| latest(data.as_bytes(), true, &build(id), true).unwrap();
        assert_eq!(choose("v1.0.0").unwrap().build.tag, tag);
        assert_eq!(choose("nightly-20280630-ffffaaaa").unwrap().build.tag, tag);
        assert_eq!(choose("nightly-20280704-00ffaa00"), None);
        assert_eq!(choose(tag), None);
        for bad in [
            "nightly-20270229-11223344",
            "nightly-20260931-11223344",
            "nightly-20261230-FEEDFFFF",
            "nightly-20261230-fffffffff",
            "v1.00.0",
            "v1.2.3/../x",
            "v+1.0.0",
        ] {
            assert!(!build(bad).valid(), "{bad}");
        }
    }
    #[test]
    fn asset_ambiguity_or_another_source_is_rejected() {
        let current = build("v0.9.0");
        let rejected = |value: Value| {
            assert!(latest(value.to_string().as_bytes(), false, &current, false).is_err())
        };
        for (field, val) in [
            ("size", json!(0)),
            ("size", json!(MAX_ARCHIVE + 1)),
            ("state", json!("new")),
            ("digest", json!(null)),
            ("digest", json!("sha256:0123")),
            (
                "browser_download_url",
                json!("https://github.com.invalid/redirect"),
            ),
            (
                "browser_download_url",
                json!(format!(
                    "{BASE}/download/v0.8.0/{}",
                    build("v0.8.0").name(false)
                )),
            ),
        ] {
            let mut item = entry("v0.10.0");
            item["assets"][0][field] = val;
            rejected(item);
        }
        let mut duplicate = entry("v0.10.0");
        let first = duplicate["assets"][0].clone();
        duplicate["assets"].as_array_mut().unwrap().push(first);
        rejected(duplicate);
        let mut draft = entry("v0.10.0");
        draft["draft"] = json!(true);
        rejected(draft);
        rejected(entry("nightly-20280701-de112233"));
    }
    #[test]
    fn sha_manifest_requires_unique_exact_name_and_both_hashes() {
        let item = exact(
            entry("v0.10.0").to_string().as_bytes(),
            &build("v0.10.0"),
            false,
        )
        .unwrap()
        .package;
        let line = format!("{}  {}\n", item.sha, item.name);
        assert!(verify_manifest(line.as_bytes(), &item).is_ok());
        for bogus in [
            line.repeat(2),
            line.replacen('e', "0", 1),
            line.replace("  ", " "),
            line.replace("GazChess", "../GazChess"),
            String::new(),
        ] {
            assert_eq!(
                verify_manifest(bogus.as_bytes(), &item),
                Err(Error::Integrity)
            );
        }
    }
}
