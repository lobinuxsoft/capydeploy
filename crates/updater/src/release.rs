//! GitHub release metadata and the pure "is there an update?" decision.

use semver::Version;
use serde::{Deserialize, Serialize};

/// Name of the checksum manifest uploaded by `release.yml`.
pub const CHECKSUMS_ASSET: &str = "checksums-sha256.txt";

/// Subset of the GitHub `GET /repos/{owner}/{repo}/releases/latest` payload.
#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

/// A single release asset.
#[derive(Debug, Clone, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
    /// GitHub-computed digest, e.g. `sha256:<hex>`. Absent on old releases.
    #[serde(default)]
    pub digest: Option<String>,
}

/// Everything the UI and the installer need about an available update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub release_url: String,
    pub notes: String,
    pub asset_name: String,
    pub download_url: String,
    pub size: u64,
    /// Expected SHA-256 (lowercase hex) when GitHub published a digest.
    pub sha256: Option<String>,
    /// URL of `checksums-sha256.txt`, used when `sha256` is missing.
    pub checksums_url: Option<String>,
}

/// Parses a version or tag such as `v1.2.3` / `1.2.3`.
pub fn parse_version(raw: &str) -> Option<Version> {
    let trimmed = raw.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    Version::parse(trimmed).ok()
}

/// Extracts the lowercase hex from a GitHub digest (`sha256:<hex>`).
pub fn sha256_from_digest(digest: &str) -> Option<String> {
    let hex = digest.trim().strip_prefix("sha256:")?;
    is_sha256_hex(hex).then(|| hex.to_ascii_lowercase())
}

/// Finds the hash for `asset_name` in a `sha256sum` style manifest.
pub fn parse_checksums(manifest: &str, asset_name: &str) -> Option<String> {
    manifest.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        let name = name.strip_prefix("./").unwrap_or(name);
        (name == asset_name && is_sha256_hex(hash)).then(|| hash.to_ascii_lowercase())
    })
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Decides whether `release` is an installable update over `current`.
///
/// Returns `None` when the release is not newer, is a draft/prerelease,
/// the asset for this install method is not uploaded yet (release-please
/// publishes the release before `release.yml` attaches the files), or
/// there is no way to verify the download.
pub fn evaluate(release: &Release, current: &str, asset_name: &str) -> Option<UpdateInfo> {
    if release.draft || release.prerelease {
        return None;
    }
    let current_v = parse_version(current)?;
    let latest_v = parse_version(&release.tag_name)?;
    if latest_v <= current_v {
        return None;
    }

    let asset = release.assets.iter().find(|a| a.name == asset_name)?;
    if !asset.browser_download_url.starts_with("https://") {
        return None;
    }

    let sha256 = asset.digest.as_deref().and_then(sha256_from_digest);
    let checksums_url = release
        .assets
        .iter()
        .find(|a| a.name == CHECKSUMS_ASSET)
        .map(|a| a.browser_download_url.clone())
        .filter(|url| url.starts_with("https://"));
    if sha256.is_none() && checksums_url.is_none() {
        tracing::warn!(
            asset_name,
            "release has no digest or checksum manifest; skipping"
        );
        return None;
    }

    Some(UpdateInfo {
        current_version: current_v.to_string(),
        latest_version: latest_v.to_string(),
        release_url: release.html_url.clone(),
        notes: release.body.clone().unwrap_or_default(),
        asset_name: asset.name.clone(),
        download_url: asset.browser_download_url.clone(),
        size: asset.size,
        sha256,
        checksums_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "ebbca4e5a5c4cd7a1512e444c536ab75b6a246ced0dc28907cfc016e88ee7d7c";

    fn asset(name: &str, digest: Option<&str>) -> Asset {
        Asset {
            name: name.into(),
            browser_download_url: format!("https://github.com/o/r/releases/download/v1.3.0/{name}"),
            size: 42,
            digest: digest.map(str::to_owned),
        }
    }

    fn release(tag: &str, assets: Vec<Asset>) -> Release {
        Release {
            tag_name: tag.into(),
            name: None,
            body: Some("notes".into()),
            html_url: "https://github.com/o/r/releases/tag/v1.3.0".into(),
            draft: false,
            prerelease: false,
            assets,
        }
    }

    fn hub_with_digest() -> Asset {
        asset("CapyDeploy_Hub.AppImage", Some(&format!("sha256:{HASH}")))
    }

    #[test]
    fn parses_versions_with_and_without_prefix() {
        assert_eq!(parse_version("v1.2.3"), Version::parse("1.2.3").ok());
        assert_eq!(parse_version(" 1.2.3 "), Version::parse("1.2.3").ok());
        assert_eq!(parse_version("V2.0.0"), Version::parse("2.0.0").ok());
        assert!(parse_version("dev").is_none());
        assert!(parse_version("").is_none());
    }

    #[test]
    fn newer_release_is_an_update() {
        let info = evaluate(
            &release("v1.3.0", vec![hub_with_digest()]),
            "1.2.2",
            "CapyDeploy_Hub.AppImage",
        )
        .expect("update");
        assert_eq!(info.latest_version, "1.3.0");
        assert_eq!(info.current_version, "1.2.2");
        assert_eq!(info.sha256.as_deref(), Some(HASH));
        assert_eq!(info.notes, "notes");
        assert!(info.checksums_url.is_none());
    }

    #[test]
    fn same_or_older_release_is_not_an_update() {
        let r = release("v1.2.2", vec![hub_with_digest()]);
        assert!(evaluate(&r, "1.2.2", "CapyDeploy_Hub.AppImage").is_none());
        assert!(evaluate(&r, "1.10.0", "CapyDeploy_Hub.AppImage").is_none());
    }

    #[test]
    fn prerelease_and_draft_are_ignored() {
        let mut r = release("v9.0.0", vec![hub_with_digest()]);
        r.prerelease = true;
        assert!(evaluate(&r, "1.0.0", "CapyDeploy_Hub.AppImage").is_none());
        r.prerelease = false;
        r.draft = true;
        assert!(evaluate(&r, "1.0.0", "CapyDeploy_Hub.AppImage").is_none());
    }

    #[test]
    fn release_without_our_asset_yet_is_ignored() {
        // release-please creates the release before release.yml uploads files.
        let r = release("v1.3.0", vec![]);
        assert!(evaluate(&r, "1.2.2", "CapyDeploy_Hub.AppImage").is_none());
    }

    #[test]
    fn unparseable_current_version_never_updates() {
        let r = release("v1.3.0", vec![hub_with_digest()]);
        assert!(evaluate(&r, "dev", "CapyDeploy_Hub.AppImage").is_none());
    }

    #[test]
    fn falls_back_to_checksum_manifest_without_digest() {
        let r = release(
            "v1.3.0",
            vec![
                asset("CapyDeploy_Hub.AppImage", None),
                asset(CHECKSUMS_ASSET, None),
            ],
        );
        let info = evaluate(&r, "1.2.2", "CapyDeploy_Hub.AppImage").expect("update");
        assert!(info.sha256.is_none());
        assert!(info.checksums_url.unwrap().ends_with(CHECKSUMS_ASSET));
    }

    #[test]
    fn unverifiable_release_is_ignored() {
        let r = release("v1.3.0", vec![asset("CapyDeploy_Hub.AppImage", None)]);
        assert!(evaluate(&r, "1.2.2", "CapyDeploy_Hub.AppImage").is_none());
    }

    #[test]
    fn non_https_asset_is_ignored() {
        let mut a = hub_with_digest();
        a.browser_download_url = "http://example.com/CapyDeploy_Hub.AppImage".into();
        assert!(
            evaluate(
                &release("v1.3.0", vec![a]),
                "1.2.2",
                "CapyDeploy_Hub.AppImage"
            )
            .is_none()
        );
    }

    #[test]
    fn digest_parsing() {
        assert_eq!(
            sha256_from_digest(&format!("sha256:{}", HASH.to_uppercase())).as_deref(),
            Some(HASH)
        );
        assert!(sha256_from_digest("sha512:abcd").is_none());
        assert!(sha256_from_digest("sha256:xyz").is_none());
    }

    #[test]
    fn checksum_manifest_parsing() {
        let manifest = format!(
            "{HASH}  CapyDeploy_Hub.AppImage\n{}  *capydeploy-windows-amd64.zip\nbad line\n",
            "a".repeat(64)
        );
        assert_eq!(
            parse_checksums(&manifest, "CapyDeploy_Hub.AppImage").as_deref(),
            Some(HASH)
        );
        assert_eq!(
            parse_checksums(&manifest, "capydeploy-windows-amd64.zip"),
            Some("a".repeat(64))
        );
        assert!(parse_checksums(&manifest, "missing").is_none());
    }

    #[test]
    fn deserializes_github_payload() {
        let json = format!(
            r#"{{"tag_name":"v1.2.2","html_url":"https://x","draft":false,"prerelease":false,
            "body":null,"assets":[{{"name":"CapyDeploy_Hub.AppImage","size":1,
            "browser_download_url":"https://y","digest":"sha256:{HASH}"}}]}}"#
        );
        let r: Release = serde_json::from_str(&json).unwrap();
        assert_eq!(
            r.assets[0].digest.as_deref(),
            Some(format!("sha256:{HASH}").as_str())
        );
        assert!(r.body.is_none());
    }
}
