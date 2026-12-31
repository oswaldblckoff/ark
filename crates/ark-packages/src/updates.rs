use std::io::Read;
use std::time::Duration;

use ark_types::{ArkError, SemVer};
use serde::{Deserialize, Serialize};

use crate::installer::build_native_tls_agent;
use crate::manifest::CatalogFeed;

pub const DEFAULT_GITHUB_REPO_SLUG: &str = "oswaldblckoff/ark";
pub const DEFAULT_REMOTE_MIRRORS_URL: &str =
    "https://raw.githubusercontent.com/oswaldblckoff/ark/main/catalogs/default-mirrors.json";

const MAX_FEED_JSON_BYTES: u64 = 4 * 1024 * 1024;
const MAX_RELEASE_JSON_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseInstallerAsset {
    pub name: String,
    pub size_bytes: u64,
    pub download_url: String,
    pub platform: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseUpdateCheckReport {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub release_title: String,
    pub release_notes: String,
    pub published_at: Option<String>,
    pub assets: Vec<ReleaseInstallerAsset>,
    pub status_message: String,
}

#[derive(Debug, Deserialize)]
struct GithubAssetDto {
    name: String,
    size: u64,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseDto {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAssetDto>,
}

/// Returns `true` if `candidate` is strictly newer than `current` according to SemVer 2.0.0.
pub fn is_semver_newer(candidate: &SemVer, current: &SemVer) -> bool {
    let cand_core = (candidate.major, candidate.minor, candidate.patch);
    let curr_core = (current.major, current.minor, current.patch);
    if cand_core != curr_core {
        return cand_core > curr_core;
    }
    match (&candidate.prerelease, &current.prerelease) {
        (None, Some(_)) => true,
        (Some(_), None) => false,
        (Some(a), Some(b)) => a > b,
        (None, None) => false,
    }
}

fn classify_asset_platform(file_name: &str) -> &'static str {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".exe") || lower.ends_with(".msi") {
        "windows"
    } else if lower.ends_with(".dmg") || lower.ends_with(".app.tar.gz") || lower.contains("macos") {
        "macos"
    } else if lower.ends_with(".appimage") || lower.ends_with(".deb") || lower.ends_with(".rpm") {
        "linux"
    } else if lower.ends_with(".apk") || lower.ends_with(".aab") {
        "android"
    } else {
        "other"
    }
}

pub fn parse_github_release_payload(
    current_version: &str,
    raw_json: &str,
) -> Result<ReleaseUpdateCheckReport, ArkError> {
    let current_sv = SemVer::parse(current_version)?;
    let dto: GithubReleaseDto = serde_json::from_str(raw_json)
        .map_err(|e| ArkError::InvalidManifest(format!("invalid GitHub release JSON: {e}")))?;

    let clean_latest = dto.tag_name.trim().trim_start_matches('v').to_owned();
    let latest_sv = SemVer::parse(&clean_latest)?;
    let update_available =
        !dto.draft && !dto.prerelease && is_semver_newer(&latest_sv, &current_sv);

    let assets = dto
        .assets
        .into_iter()
        .map(|a| ReleaseInstallerAsset {
            platform: classify_asset_platform(&a.name).to_owned(),
            name: a.name,
            size_bytes: a.size,
            download_url: a.browser_download_url,
        })
        .collect();

    let status_message = if update_available {
        format!("Major update v{clean_latest} is available (current: v{current_version}).")
    } else {
        format!("ARK v{current_version} is up to date.")
    };

    Ok(ReleaseUpdateCheckReport {
        current_version: current_version.to_owned(),
        latest_version: clean_latest.clone(),
        update_available,
        release_url: dto.html_url,
        release_title: dto.name.unwrap_or_else(|| format!("ARK v{clean_latest}")),
        release_notes: dto.body.unwrap_or_default(),
        published_at: dto.published_at,
        assets,
        status_message,
    })
}

/// User-initiated check against GitHub Releases (`GET /repos/<slug>/releases/latest`).
/// Never runs automatically in the background; respects ARK's strict offline-first privacy model.
pub fn check_github_major_release(
    current_version: &str,
    repo_slug: Option<&str>,
) -> Result<ReleaseUpdateCheckReport, ArkError> {
    let slug = repo_slug
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_GITHUB_REPO_SLUG);
    let api_url = format!("https://api.github.com/repos/{slug}/releases/latest");
    let repo_releases_url = format!("https://github.com/{slug}/releases");

    let agent = build_native_tls_agent(Duration::from_secs(10), Duration::from_secs(15), false);
    let resp = agent
        .get(&api_url)
        .header("User-Agent", &format!("ARK/{current_version}"))
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| ArkError::TransferFailure(format!("release check connection failed: {e}")))?;

    let code = resp.status().as_u16();
    if code == 404 {
        return Ok(ReleaseUpdateCheckReport {
            current_version: current_version.to_owned(),
            latest_version: current_version.to_owned(),
            update_available: false,
            release_url: repo_releases_url,
            release_title: format!("ARK v{current_version}"),
            release_notes: String::new(),
            published_at: None,
            assets: Vec::new(),
            status_message: format!(
                "You are running ARK v{current_version} (no newer public release published on GitHub yet)."
            ),
        });
    }
    if code != 200 {
        return Err(ArkError::TransferFailure(format!(
            "GitHub Releases API returned HTTP {code}"
        )));
    }

    let mut raw = String::new();
    resp.into_body()
        .into_reader()
        .take(MAX_RELEASE_JSON_BYTES)
        .read_to_string(&mut raw)
        .map_err(|e| ArkError::TransferFailure(format!("failed reading release response: {e}")))?;

    parse_github_release_payload(current_version, &raw)
}

/// Fetches and validates a signed/versioned `CatalogFeed` JSON over OS Native-TLS HTTPS
/// so users can receive new mirrors and knowledge packages without reinstalling ARK.
pub fn fetch_remote_catalog_feed_json(
    feed_url: Option<&str>,
    current_version: &str,
) -> Result<String, ArkError> {
    let url = feed_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_REMOTE_MIRRORS_URL);

    let agent = build_native_tls_agent(Duration::from_secs(10), Duration::from_secs(20), false);
    let resp = agent
        .get(url)
        .header("User-Agent", &format!("ARK/{current_version}"))
        .call()
        .map_err(|e| ArkError::TransferFailure(format!("mirror feed download failed: {e}")))?;

    let code = resp.status().as_u16();
    if code != 200 {
        return Err(ArkError::TransferFailure(format!(
            "mirror feed endpoint returned HTTP {code}"
        )));
    }

    let mut raw = String::new();
    resp.into_body()
        .into_reader()
        .take(MAX_FEED_JSON_BYTES)
        .read_to_string(&mut raw)
        .map_err(|e| ArkError::TransferFailure(format!("failed reading mirror feed body: {e}")))?;

    // Validate JSON schema & every manifest before accepting
    let parsed: CatalogFeed = serde_json::from_str(&raw)
        .map_err(|e| ArkError::InvalidManifest(format!("remote catalog feed invalid JSON: {e}")))?;
    for pkg in &parsed.packages {
        pkg.validate()?;
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_upgrade_comparison_handles_major_minor_patch_and_prereleases() {
        let v012 = SemVer::parse("0.1.2").expect("0.1.2");
        let v020_rc = SemVer::parse("0.2.0-rc.1").expect("0.2.0-rc.1");
        let v020 = SemVer::parse("0.2.0").expect("0.2.0");
        let v100 = SemVer::parse("1.0.0").expect("1.0.0");

        assert!(!is_semver_newer(&v012, &v012));
        assert!(is_semver_newer(&v020_rc, &v012));
        assert!(is_semver_newer(&v020, &v020_rc));
        assert!(is_semver_newer(&v100, &v020));
        assert!(!is_semver_newer(&v012, &v020));
    }

    #[test]
    fn parses_github_release_json_and_matches_platform_installers() {
        let sample = serde_json::json!({
            "tag_name": "v0.2.0",
            "name": "ARK v0.2.0 — Major Release",
            "body": "Highlights:\n- Full global Knowledge Graph\n- 26 verified offline mirrors",
            "html_url": "https://github.com/oswaldblckoff/ark/releases/tag/v0.2.0",
            "published_at": "2026-12-30T10:00:00Z",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "ARK_0.2.0_x64-setup.exe",
                    "size": 7_340_032u64,
                    "browser_download_url": "https://github.com/oswaldblckoff/ark/releases/download/v0.2.0/ARK_0.2.0_x64-setup.exe"
                },
                {
                    "name": "ARK_0.2.0_aarch64.dmg",
                    "size": 8_120_000u64,
                    "browser_download_url": "https://github.com/oswaldblckoff/ark/releases/download/v0.2.0/ARK_0.2.0_aarch64.dmg"
                },
                {
                    "name": "ARK_0.2.0_amd64.AppImage",
                    "size": 12_400_000u64,
                    "browser_download_url": "https://github.com/oswaldblckoff/ark/releases/download/v0.2.0/ARK_0.2.0_amd64.AppImage"
                }
            ]
        })
        .to_string();

        let rep = parse_github_release_payload("0.1.2", &sample).expect("parse release");
        assert!(rep.update_available);
        assert_eq!(rep.latest_version, "0.2.0");
        assert_eq!(rep.assets.len(), 3);
        assert_eq!(rep.assets[0].platform, "windows");
        assert_eq!(rep.assets[1].platform, "macos");
        assert_eq!(rep.assets[2].platform, "linux");

        let up_to_date = parse_github_release_payload("0.2.0", &sample).expect("same ver");
        assert!(!up_to_date.update_available);
    }
}
