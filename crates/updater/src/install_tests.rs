use std::io::Write;
use std::sync::Mutex;

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

/// Serves `body` once per connection on 127.0.0.1 and returns the base URL.
async fn serve(body: Vec<u8>, status: u16) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let body = body.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let mut req = Vec::new();
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    req.extend_from_slice(&buf[..n]);
                }
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            });
        }
    });
    format!("http://{addr}")
}

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn info(url: String, asset: &str, sha256: Option<String>) -> UpdateInfo {
    UpdateInfo {
        current_version: "1.2.2".into(),
        latest_version: "1.3.0".into(),
        release_url: String::new(),
        notes: String::new(),
        asset_name: asset.into(),
        download_url: url,
        size: 0,
        sha256,
        checksums_url: None,
    }
}

fn no_progress() -> impl Fn(u64, Option<u64>) + Send + Sync {
    |_, _| {}
}

#[tokio::test]
async fn download_verifies_hash_and_reports_progress() {
    let body = vec![7u8; 100_000];
    let base = serve(body.clone(), 200).await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("f");
    let seen = Mutex::new(Vec::new());
    let progress = |d: u64, t: Option<u64>| seen.lock().unwrap().push((d, t));

    download_verified(
        &reqwest::Client::new(),
        &format!("{base}/f"),
        &dest,
        &sha(&body),
        &progress,
    )
    .await
    .unwrap();

    assert_eq!(std::fs::read(&dest).unwrap(), body);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.last(), Some(&(100_000, Some(100_000))));
}

/// Serves `body` with no Content-Length, closing the connection to end it.
async fn serve_without_length(body: Vec<u8>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let Ok((mut sock, _)) = listener.accept().await else {
            return;
        };
        let mut buf = [0u8; 4096];
        let mut req = Vec::new();
        while !req.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                return;
            }
            req.extend_from_slice(&buf[..n]);
        }
        let _ = sock
            .write_all(b"HTTP/1.1 200 X\r\nConnection: close\r\n\r\n")
            .await;
        let _ = sock.write_all(&body).await;
        let _ = sock.shutdown().await;
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn download_without_length_reports_the_end() {
    let body = vec![3u8; 50_000];
    let base = serve_without_length(body.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("f");
    let seen = Mutex::new(Vec::new());
    let progress = |d: u64, t: Option<u64>| seen.lock().unwrap().push((d, t));

    download_verified(
        &reqwest::Client::new(),
        &format!("{base}/f"),
        &dest,
        &sha(&body),
        &progress,
    )
    .await
    .unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen.first(), Some(&(0, None)));
    assert_eq!(seen.last(), Some(&(50_000, Some(50_000))));
}

#[tokio::test]
async fn download_with_wrong_hash_is_removed() {
    let base = serve(b"tampered".to_vec(), 200).await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("f");

    let err = download_verified(
        &reqwest::Client::new(),
        &format!("{base}/f"),
        &dest,
        &"0".repeat(64),
        &no_progress(),
    )
    .await
    .unwrap_err();

    assert!(matches!(err, UpdateError::Checksum { .. }));
    assert!(!dest.exists());
}

#[tokio::test]
async fn http_error_is_reported() {
    let base = serve(Vec::new(), 404).await;
    let dir = tempfile::tempdir().unwrap();
    let err = download_verified(
        &reqwest::Client::new(),
        &format!("{base}/f"),
        &dir.path().join("f"),
        &"0".repeat(64),
        &no_progress(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, UpdateError::Status(404)));
}

#[cfg(unix)]
#[tokio::test]
async fn appimage_is_replaced_in_place() {
    use std::os::unix::fs::PermissionsExt;

    let new_image = b"#!/bin/sh\necho new\n".to_vec();
    let base = serve(new_image.clone(), 200).await;
    let dir = tempfile::tempdir().unwrap();
    let appimage = dir.path().join("CapyDeploy_Agent.AppImage");
    std::fs::write(&appimage, b"old").unwrap();
    let target = InstallTarget::AppImage {
        path: appimage.clone(),
    };
    let info = info(
        format!("{base}/a"),
        "CapyDeploy_Agent.AppImage",
        Some(sha(&new_image)),
    );

    install(
        &reqwest::Client::new(),
        App::Agent,
        &target,
        &info,
        &no_progress(),
    )
    .await
    .unwrap();

    assert_eq!(std::fs::read(&appimage).unwrap(), new_image);
    let mode = std::fs::metadata(&appimage).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
    // No leftover partial download.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn appimage_untouched_when_hash_fails() {
    let base = serve(b"evil".to_vec(), 200).await;
    let dir = tempfile::tempdir().unwrap();
    let appimage = dir.path().join("CapyDeploy_Hub.AppImage");
    std::fs::write(&appimage, b"old").unwrap();
    let target = InstallTarget::AppImage {
        path: appimage.clone(),
    };
    let info = info(
        format!("{base}/a"),
        "CapyDeploy_Hub.AppImage",
        Some("1".repeat(64)),
    );

    assert!(
        install(
            &reqwest::Client::new(),
            App::Hub,
            &target,
            &info,
            &no_progress()
        )
        .await
        .is_err()
    );
    assert_eq!(std::fs::read(&appimage).unwrap(), b"old");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn checksum_manifest_is_used_without_digest() {
    let payload = b"payload".to_vec();
    let manifest = format!("{}  CapyDeploy_Hub.AppImage\n", sha(&payload));
    let manifest_base = serve(manifest.into_bytes(), 200).await;
    let client = reqwest::Client::new();
    let mut i = info(String::new(), "CapyDeploy_Hub.AppImage", None);
    i.checksums_url = Some(format!("{manifest_base}/checksums-sha256.txt"));

    assert_eq!(expected_sha256(&client, &i).await.unwrap(), sha(&payload));

    i.asset_name = "other".into();
    assert!(matches!(
        expected_sha256(&client, &i).await,
        Err(UpdateError::MissingChecksum(_))
    ));
}

#[test]
fn extracts_binary_from_tar_gz() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("a.tar.gz");
    {
        let gz = flate2::write::GzEncoder::new(
            File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        );
        let mut tar = tar::Builder::new(gz);
        for (name, data) in [
            ("./capydeploy-agent-tauri", b"agent".as_slice()),
            ("./capydeploy-hub-tauri", b"hub"),
        ] {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o755);
            h.set_cksum();
            tar.append_data(&mut h, name, data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }
    let out = dir.path().join("out");
    extract_from_tar_gz(&archive, "capydeploy-hub-tauri", &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), b"hub");
    assert!(matches!(
        extract_from_tar_gz(&archive, "missing", &out),
        Err(UpdateError::Archive(_))
    ));
}

#[test]
fn extracts_exe_from_zip() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("a.zip");
    {
        let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("capydeploy-hub-tauri.exe", opts).unwrap();
        zip.write_all(b"hub-exe").unwrap();
        zip.start_file("capydeploy-agent-tauri.exe", opts).unwrap();
        zip.write_all(b"agent-exe").unwrap();
        zip.finish().unwrap();
    }
    let out = dir.path().join("out.exe");
    extract_from_zip(&archive, "capydeploy-agent-tauri.exe", &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), b"agent-exe");
    assert!(extract_from_zip(&archive, "nope.exe", &out).is_err());
}
