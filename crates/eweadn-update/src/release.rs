//! GitHub release lookup.

use crate::tools::{curl_get, ensure_tool};
use crate::version::Version;
use crate::UpdateError;
use serde::{Deserialize, Serialize};

/// A downloadable release asset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

/// The subset of the GitHub release object the updater cares about.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

/// Result of comparing the installed version with the latest GitHub release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    UpToDate,
    Available,
    NoReleases,
}

/// Serializable description of the latest release vs. the installed version.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Availability {
    pub state: UpdateState,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub tag: Option<String>,
    pub name: Option<String>,
    pub notes: Option<String>,
    pub url: Option<String>,
    pub published_at: Option<String>,
    pub assets: Vec<Asset>,
}

impl Availability {
    pub fn available(&self) -> bool {
        self.state == UpdateState::Available
    }

    pub fn latest(&self) -> Option<Version> {
        self.latest_version.as_deref().and_then(Version::parse)
    }

    fn no_releases(current: &str) -> Availability {
        Availability {
            state: UpdateState::NoReleases,
            current_version: current.to_string(),
            latest_version: None,
            tag: None,
            name: None,
            notes: None,
            url: None,
            published_at: None,
            assets: Vec::new(),
        }
    }
}

/// API root, overridable for tests / mirrors.
pub fn api_base() -> String {
    std::env::var("EWEADN_UPDATE_API")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "https://api.github.com".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn latest_release_url(repo: &str) -> String {
    format!("{}/repos/{repo}/releases/latest", api_base())
}

/// Compare `current` with the latest release of `repo`.
pub fn check(repo: &str, current: &str) -> Result<Availability, UpdateError> {
    ensure_tool("curl")?;
    let current_version =
        Version::parse(current).ok_or_else(|| UpdateError::Version(current.to_string()))?;
    let (status, body) = curl_get(&latest_release_url(repo))?;
    if status == 404 {
        return Ok(Availability::no_releases(&current_version.to_string()));
    }
    if !(200..300).contains(&status) {
        let message = body.trim().chars().take(300).collect::<String>();
        return Err(UpdateError::HttpStatus { status, message });
    }
    let release: Release = serde_json::from_str(&body)
        .map_err(|error| UpdateError::Json(format!("无法解析 GitHub Release: {error}")))?;
    let latest = Version::parse(&release.tag_name)
        .ok_or_else(|| UpdateError::Version(release.tag_name.clone()))?;
    let state = if latest > current_version {
        UpdateState::Available
    } else {
        UpdateState::UpToDate
    };
    Ok(Availability {
        state,
        current_version: current_version.to_string(),
        latest_version: Some(latest.to_string()),
        tag: Some(release.tag_name.clone()),
        name: release.name.clone(),
        notes: release.body.clone(),
        url: release.html_url.clone(),
        published_at: release.published_at.clone(),
        assets: release.assets,
    })
}

/// Check against the configured/default repository and the crate version.
pub fn check_default() -> Result<Availability, UpdateError> {
    check(&crate::repo(), crate::current_version())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_releases_result_serializes() {
        let availability = Availability::no_releases("0.2.0");
        let json = serde_json::to_value(&availability).unwrap();
        assert_eq!(json["state"], "no_releases");
        assert_eq!(json["current_version"], "0.2.0");
        assert!(json["latest_version"].is_null());
    }

    #[test]
    fn release_json_is_parsed() {
        let json = r#"{
            "tag_name": "v0.3.0",
            "name": "EWEADN 0.3.0",
            "body": "fixes",
            "html_url": "https://example.invalid/release",
            "published_at": "2026-01-01T00:00:00Z",
            "assets": [
                {"name": "eweadn-0.3.0-x86_64-unknown-linux-gnu.tar.gz",
                 "browser_download_url": "https://example.invalid/a.tar.gz", "size": 42}
            ]
        }"#;
        let release: Release = serde_json::from_str(json).unwrap();
        assert_eq!(release.tag_name, "v0.3.0");
        assert_eq!(release.assets.len(), 1);
        assert_eq!(release.assets[0].size, 42);
    }
}
