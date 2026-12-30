//! The releases published on GitHub, and the one to offer.

use std::path::{Path, PathBuf};

use honeypot_download::{DownloadError, Wanted, agent};
use semver::Version;
use serde::Deserialize;

use crate::Package;

/// Where the releases are listed, the newest first.
pub const RELEASES: &str = "https://api.github.com/repos/gleborgne/honeypot/releases?per_page=20";
/// Another list, for a check.
const RELEASES_ENV: &str = "HONEYPOT_RELEASES_URL";
/// The longest list read: 2 MB.
const MAX_LIST: u64 = 2 * 1024 * 1024;
const MAX_NEWS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    #[error(transparent)]
    Download(#[from] DownloadError),
    /// The list of the releases is not what is expected.
    #[error("the list of the releases cannot be read: {0}")]
    Unreadable(String),
}

/// A release newer than this copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// The first lines of what is new, without their Markdown.
    pub news: Vec<String>,
    /// Its page.
    pub page: String,
    pub file: Wanted,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    size: u64,
    browser_download_url: String,
    /// `sha256:<hexadecimal>`.
    #[serde(default)]
    digest: Option<String>,
}

/// Asks GitHub for a release newer than `current` for this `package`.
pub fn find(current: &str, package: Package) -> Result<Option<Release>, UpdateError> {
    let url = std::env::var(RELEASES_ENV).unwrap_or_else(|_| RELEASES.to_owned());
    let network = |e: ureq::Error| DownloadError::Network(e.to_string());
    let mut response = agent(&url)
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(network)?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(DownloadError::Network(format!("HTTP {status}")).into());
    }
    let list = (response.body_mut().with_config().limit(MAX_LIST))
        .read_to_string()
        .map_err(network)?;
    choose(&list, current, package)
}

/// The newest release of `list` after `current` that has the file of `package`. The person who has
/// a trial version (`0.3.0-beta.1`) gets the next ones; the others never do.
pub fn choose(list: &str, current: &str, package: Package) -> Result<Option<Release>, UpdateError> {
    let unreadable = |e: &dyn std::fmt::Display| UpdateError::Unreadable(e.to_string());
    let current = Version::parse(current).map_err(|e| unreadable(&e))?;
    let releases: Vec<GitHubRelease> = serde_json::from_str(list).map_err(|e| unreadable(&e))?;
    let newest = (releases.into_iter())
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let tag = &release.tag_name;
            let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
            let fits = version.pre.is_empty() || !current.pre.is_empty();
            let file = file_of(&release, &version, package).filter(|_| fits)?;
            (version > current).then_some((version, release, file))
        })
        .max_by(|(a, ..), (b, ..)| a.cmp(b));
    Ok(newest.map(|(version, release, file)| Release {
        version: version.to_string(),
        news: news(release.body.as_deref().unwrap_or_default()),
        page: release.html_url,
        file,
    }))
}

/// `None` while the file, or its digest, is not there.
fn file_of(release: &GitHubRelease, version: &Version, package: Package) -> Option<Wanted> {
    let name = package.file_name(&version.to_string());
    let asset = release.assets.iter().find(|a| a.name == name)?;
    let sha256 = asset.digest.as_deref()?.strip_prefix("sha256:")?;
    Some(Wanted {
        name,
        url: asset.browser_download_url.clone(),
        size: asset.size,
        sha256: sha256.to_lowercase(),
    })
}

/// The first items of the first list of the release notes.
fn news(notes: &str) -> Vec<String> {
    (notes.lines())
        .map(str::trim_end)
        .filter_map(|line| line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")))
        // What GitHub adds by itself names pull requests and people.
        .filter(|line| !line.contains("github.com/"))
        .map(|line| line.replace(['*', '`'], "").trim().to_owned())
        .filter(|line| !line.is_empty())
        .take(MAX_NEWS)
        .collect()
}

/// Downloads the file of `release` in `folder`, and removes the older ones. `progress`: the bytes
/// done and the total.
pub fn download(
    release: &Release,
    folder: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, UpdateError> {
    forget_others(folder, &release.file.name);
    let files = std::slice::from_ref(&release.file);
    let paths = honeypot_download::download(&agent(&release.file.url), files, folder, progress)?;
    Ok(paths.into_iter().next().unwrap_or_default())
}

/// The downloaded file of `release`, if it is already in `folder`.
pub fn downloaded(release: &Release, folder: &Path) -> Option<PathBuf> {
    let path = folder.join(&release.file.name);
    let size = std::fs::metadata(&path).ok()?.len();
    (size == release.file.size).then_some(path)
}

/// Removes the packages of other versions.
fn forget_others(folder: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let package = name.trim_end_matches(".part");
        let ours = (package.starts_with("HoneyPot-") && package.ends_with("-setup.exe"))
            || (package.starts_with("honeypot_") && package.ends_with(".deb"));
        if ours && package != keep {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn release(tag: &str, files: &[&str]) -> serde_json::Value {
        let assets: Vec<_> = (files.iter())
            .map(|name| {
                json!({
                    "name": name,
                    "size": 3,
                    "browser_download_url": format!("https://example.com/{name}"),
                    "digest": "sha256:ABC",
                })
            })
            .collect();
        json!({ "tag_name": tag, "html_url": format!("https://example.com/{tag}"), "assets": assets })
    }

    fn setup(version: &str) -> serde_json::Value {
        let name = format!("HoneyPot-{version}-windows-x64-setup.exe");
        release(&format!("v{version}"), &[&name])
    }

    fn chosen(list: Vec<serde_json::Value>, current: &str) -> Option<String> {
        let list = json!(list).to_string();
        choose(&list, current, Package::WindowsSetup)
            .unwrap()
            .map(|r| r.version)
    }

    #[test]
    fn the_newest_release_is_taken_whatever_the_order() {
        let list = || vec![setup("0.9.0"), setup("0.10.0"), setup("0.2.0")];
        assert_eq!(chosen(list(), "0.2.0").as_deref(), Some("0.10.0"));
        assert_eq!(chosen(list(), "0.10.0"), None);
        assert_eq!(chosen(list(), "0.11.0"), None, "never an older one");
        assert_eq!(chosen(vec![], "0.2.0"), None);
    }

    #[test]
    fn trial_versions_are_for_those_who_have_one() {
        let list = || vec![setup("0.3.0-beta.2"), setup("0.2.0")];
        assert_eq!(chosen(list(), "0.2.0"), None);
        assert_eq!(chosen(list(), "0.1.0").as_deref(), Some("0.2.0"));
        let next = chosen(list(), "0.3.0-beta.1");
        assert_eq!(next.as_deref(), Some("0.3.0-beta.2"));
        let end = chosen(vec![setup("0.3.0")], "0.3.0-beta.2");
        assert_eq!(end.as_deref(), Some("0.3.0"));
    }

    #[test]
    fn a_release_without_the_file_of_this_system_is_not_offered() {
        let deb = release("v0.4.0", &["honeypot_0.4.0_amd64.deb"]);
        assert_eq!(
            chosen(vec![deb.clone(), setup("0.3.0")], "0.2.0").as_deref(),
            Some("0.3.0")
        );
        let list = json!([deb]).to_string();
        let found = choose(&list, "0.2.0", Package::Deb).unwrap().unwrap();
        assert_eq!(
            found.file.url,
            "https://example.com/honeypot_0.4.0_amd64.deb"
        );
        assert_eq!(found.file.sha256, "abc");

        let mut bare = setup("0.5.0");
        bare["assets"][0]["digest"] = json!(null);
        assert_eq!(
            chosen(vec![bare], "0.2.0"),
            None,
            "nothing to check it with"
        );
        let mut draft = setup("0.5.0");
        draft["draft"] = json!(true);
        assert_eq!(chosen(vec![draft], "0.2.0"), None);
        assert!(choose("<html>", "0.2.0", Package::Deb).is_err());
    }

    #[test]
    fn the_news_are_the_first_items_of_the_notes() {
        let notes = "Hello.\r\n\r\n- **Updates** by `HoneyPot`\r\n- Dictation\r\n\r\n## What's Changed\r\n* Fix by @me in https://github.com/x/y/pull/1\r\n";
        assert_eq!(news(notes), ["Updates by HoneyPot", "Dictation"]);
        assert!(news("").is_empty());
    }

    #[test]
    fn only_the_packages_of_other_versions_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let keep = "HoneyPot-0.3.0-windows-x64-setup.exe";
        let files = [
            keep,
            "HoneyPot-0.3.0-windows-x64-setup.exe.part",
            "HoneyPot-0.2.0-windows-x64-setup.exe",
            "HoneyPot-0.2.5-windows-x64-setup.exe.part",
            "attempt.json",
        ];
        for name in files {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        forget_others(dir.path(), keep);
        let there = |name: &str| dir.path().join(name).exists();
        assert_eq!(files.map(there), [true, true, false, false, true]);
    }
}
