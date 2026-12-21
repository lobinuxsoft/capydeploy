//! Download, verify and swap in a new release.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::UpdateError;
use crate::release::{UpdateInfo, parse_checksums};
use crate::target::{App, InstallTarget};

/// Download progress: `(downloaded_bytes, total_bytes)`.
pub type Progress<'a> = &'a (dyn Fn(u64, Option<u64>) + Send + Sync);

/// Downloads `info`, verifies its SHA-256 and replaces the running copy.
///
/// On success the new version is on disk; call
/// [`InstallTarget::relaunch`] and exit to start it.
pub async fn install(
    client: &reqwest::Client,
    app: App,
    target: &InstallTarget,
    info: &UpdateInfo,
    progress: Progress<'_>,
) -> Result<(), UpdateError> {
    let expected = expected_sha256(client, info).await?;

    match target {
        InstallTarget::AppImage { path } => {
            let dir = path
                .parent()
                .ok_or_else(|| UpdateError::Io(io::Error::other("AppImage has no parent dir")))?;
            let part = dir.join(format!(".{}.update", info.asset_name));
            let result = async {
                download_verified(client, &info.download_url, &part, &expected, progress).await?;
                replace_appimage(&part, path)
            }
            .await;
            if result.is_err() {
                let _ = std::fs::remove_file(&part);
            }
            result
        }
        InstallTarget::LinuxBinary { .. } | InstallTarget::WindowsBinary { .. } => {
            let staging = staging_dir()?;
            let result = async {
                let archive = staging.join(&info.asset_name);
                download_verified(client, &info.download_url, &archive, &expected, progress)
                    .await?;
                let new_bin = staging.join("new-binary");
                let windows = matches!(target, InstallTarget::WindowsBinary { .. });
                let (archive, out) = (archive.clone(), new_bin.clone());
                tokio::task::spawn_blocking(move || {
                    if windows {
                        extract_from_zip(&archive, app.windows_binary(), &out)
                    } else {
                        extract_from_tar_gz(&archive, app.linux_binary(), &out)
                    }?;
                    make_executable(&out)?;
                    self_replace::self_replace(&out).map_err(UpdateError::Io)
                })
                .await
                .map_err(|e| UpdateError::Io(io::Error::other(e)))?
            }
            .await;
            let _ = std::fs::remove_dir_all(&staging);
            result
        }
    }
}

async fn expected_sha256(
    client: &reqwest::Client,
    info: &UpdateInfo,
) -> Result<String, UpdateError> {
    if let Some(hash) = &info.sha256 {
        return Ok(hash.clone());
    }
    let url = info
        .checksums_url
        .as_deref()
        .ok_or_else(|| UpdateError::MissingChecksum(info.asset_name.clone()))?;
    let manifest = crate::get_checked(client, url).await?.text().await?;
    parse_checksums(&manifest, &info.asset_name)
        .ok_or_else(|| UpdateError::MissingChecksum(info.asset_name.clone()))
}

/// Streams `url` into `dest`, hashing as it goes. Deletes `dest` on mismatch.
pub async fn download_verified(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_sha256: &str,
    progress: Progress<'_>,
) -> Result<(), UpdateError> {
    let mut resp = crate::get_checked(client, url).await?;
    let total = resp.content_length();
    let mut file = tokio::fs::File::create(dest).await?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    progress(0, total);

    while let Some(chunk) = resp.chunk().await? {
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;
        progress(downloaded, total);
    }
    if total.is_none() {
        // Without Content-Length the UI cannot tell the download ended.
        progress(downloaded, Some(downloaded));
    }
    file.flush().await?;
    file.sync_all().await?;
    drop(file);

    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        let _ = tokio::fs::remove_file(dest).await;
        return Err(UpdateError::Checksum {
            expected: expected_sha256.to_ascii_lowercase(),
            actual,
        });
    }
    Ok(())
}

/// Atomically swaps a verified AppImage over the running one.
fn replace_appimage(new_file: &Path, appimage: &Path) -> Result<(), UpdateError> {
    make_executable(new_file)?;
    // Same directory, so rename is atomic; the running AppImage keeps its inode.
    std::fs::rename(new_file, appimage)?;
    Ok(())
}

/// Extracts the entry whose file name is `name` from a `.tar.gz`.
pub fn extract_from_tar_gz(archive: &Path, name: &str, out: &Path) -> Result<(), UpdateError> {
    let gz = flate2::read::GzDecoder::new(File::open(archive)?);
    let mut tar = tar::Archive::new(gz);
    for entry in tar.entries()? {
        let mut entry = entry?;
        let matches = entry.path()?.file_name().is_some_and(|f| f == name);
        if matches && entry.header().entry_type().is_file() {
            copy_to(&mut entry, out)?;
            return Ok(());
        }
    }
    Err(UpdateError::Archive(format!("{name} not found in archive")))
}

/// Extracts the entry whose file name is `name` from a `.zip`.
pub fn extract_from_zip(archive: &Path, name: &str, out: &Path) -> Result<(), UpdateError> {
    let mut zip = zip::ZipArchive::new(File::open(archive)?)
        .map_err(|e| UpdateError::Archive(e.to_string()))?;
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| UpdateError::Archive(e.to_string()))?;
        let matches = entry
            .enclosed_name()
            .and_then(|p| p.file_name().map(|f| f == name))
            .unwrap_or(false);
        if matches && entry.is_file() {
            copy_to(&mut entry, out)?;
            return Ok(());
        }
    }
    Err(UpdateError::Archive(format!("{name} not found in archive")))
}

fn copy_to(reader: &mut impl Read, out: &Path) -> io::Result<()> {
    let mut file = File::create(out)?;
    io::copy(reader, &mut file)?;
    file.sync_all()
}

fn staging_dir() -> io::Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("capydeploy-update-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg(unix)]
fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
