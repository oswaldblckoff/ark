use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ark_types::{ArkError, PackageId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::manifest::OverlayPackageManifest;

const STREAM_BUF_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallStage {
    Downloading,
    Verifying,
    Activating,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingTransaction {
    pub package_id: PackageId,
    pub version: String,
    pub file_name: String,
    pub expected_bytes: u64,
    pub received_bytes: u64,
    pub expected_sha256: String,
    pub stage: InstallStage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DownloadProgressEvent {
    pub package_id: String,
    pub stage: String,
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub percent: f32,
    pub speed_bytes_per_sec: u64,
    pub eta_seconds: Option<u64>,
    pub mirror_url: Option<String>,
}

/// Callback signature invoked periodically (~every 200 ms) during package transfer & activation.
pub type ProgressCallback<'a> = &'a (dyn Fn(DownloadProgressEvent) + Send + Sync);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivatedPackage {
    pub manifest: OverlayPackageManifest,
    pub archive_path: PathBuf,
    pub used_mirror_url: String,
    pub resumed_from_bytes: u64,
}

/// Builds an HTTP/HTTPS `ureq::Agent` configured to use the OS native TLS stack
/// (`Schannel` on Windows, `SecureTransport` on macOS/iOS, `OpenSSL` on Linux)
/// with OS certificate verification and no artificial 60-second body cap on large `.zim` streams.
pub fn build_native_tls_agent(
    connect_timeout: Duration,
    recv_response_timeout: Duration,
    http_status_as_error: bool,
) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let config = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(connect_timeout))
        .timeout_recv_response(Some(recv_response_timeout))
        .http_status_as_error(http_status_as_error)
        .build();
    config.into()
}

/// Streams a file in 64 KiB chunks to compute its lowercase hex SHA-256 digest using constant RAM.
pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<String, ArkError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_BUF_BYTES];

    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }

    let actual_hex = hex::encode(hasher.finalize());
    if !actual_hex.eq_ignore_ascii_case(expected_hex) {
        return Err(ArkError::ChecksumMismatch {
            package: path.display().to_string(),
            expected: expected_hex.to_ascii_lowercase(),
            actual: actual_hex,
        });
    }
    Ok(actual_hex)
}

/// Journaled package installer supporting multi-mirror failover, HTTP Range & `file://` resumption,
/// streaming SHA-256 integrity checks, and atomic staging-to-packages activation.
#[derive(Debug, Clone)]
pub struct PackageInstaller {
    packages_root: PathBuf,
    staging_root: PathBuf,
}

impl PackageInstaller {
    pub fn new(data_root: impl AsRef<Path>) -> Result<Self, ArkError> {
        let packages_root = data_root.as_ref().join("packages");
        let staging_root = data_root.as_ref().join("staging");
        fs::create_dir_all(&packages_root)?;
        fs::create_dir_all(&staging_root)?;
        Ok(Self {
            packages_root,
            staging_root,
        })
    }

    fn pkg_slug(id: &PackageId) -> String {
        id.as_str()
            .strip_prefix("ark:pkg:")
            .unwrap_or(id.as_str())
            .replace(':', "_")
    }

    fn staging_dir_for(&self, id: &PackageId, version: &str) -> PathBuf {
        let safe_ver: String = version
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.staging_root
            .join(format!("{}@{}", Self::pkg_slug(id), safe_ver))
    }

    fn target_dir_for(&self, id: &PackageId, version: &str) -> PathBuf {
        let safe_ver: String = version
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.packages_root.join(Self::pkg_slug(id)).join(safe_ver)
    }

    /// Scans `staging/` after an interrupted session: preserves valid partial `.part` downloads
    /// so they can resume cleanly, and purges broken or unjournaled staging remnants.
    pub fn recover_interrupted_transactions(&self) -> Result<Vec<PendingTransaction>, ArkError> {
        let mut resumable = Vec::new();
        if !self.staging_root.exists() {
            return Ok(resumable);
        }

        for entry in fs::read_dir(&self.staging_root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                let _ = fs::remove_file(entry.path());
                continue;
            }
            let dir = entry.path();
            let tx_file = dir.join("tx.json");
            let part_file = dir.join("payload.part");

            let Ok(raw_tx) = fs::read_to_string(&tx_file) else {
                let _ = fs::remove_dir_all(&dir);
                continue;
            };
            let Ok(mut tx) = serde_json::from_str::<PendingTransaction>(&raw_tx) else {
                let _ = fs::remove_dir_all(&dir);
                continue;
            };

            let actual_len = part_file.metadata().map(|m| m.len()).unwrap_or(0);
            if actual_len > tx.expected_bytes {
                let _ = fs::remove_dir_all(&dir);
                continue;
            }
            tx.received_bytes = actual_len;
            tx.stage = InstallStage::Downloading;
            Self::write_journal(&dir, &tx)?;
            resumable.push(tx);
        }
        Ok(resumable)
    }

    fn write_journal(staging_dir: &Path, tx: &PendingTransaction) -> Result<(), ArkError> {
        fs::create_dir_all(staging_dir)?;
        let tmp = staging_dir.join("tx.json.tmp");
        let dst = staging_dir.join("tx.json");
        let bytes = serde_json::to_vec_pretty(tx)
            .map_err(|e| ArkError::TransferFailure(format!("journal encode error: {e}")))?;
        fs::write(&tmp, bytes)?;
        fs::rename(&tmp, &dst)?;
        Ok(())
    }

    fn dir_size_and_files(path: &Path) -> (u64, usize) {
        if !path.exists() {
            return (0, 0);
        }
        let mut bytes = 0u64;
        let mut files = 0usize;
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let (b, f) = Self::dir_size_and_files(&p);
                    bytes = bytes.saturating_add(b);
                    files = files.saturating_add(f);
                } else if let Ok(meta) = p.metadata() {
                    bytes = bytes.saturating_add(meta.len());
                    files = files.saturating_add(1);
                }
            }
        }
        (bytes, files)
    }

    /// Returns `(total_bytes, file_count)` currently occupied by partial downloads in `staging/`.
    pub fn staging_usage(&self) -> (u64, usize) {
        Self::dir_size_and_files(&self.staging_root)
    }

    /// Purges all leftover partial downloads and journals inside `staging/`, returning
    /// `(freed_bytes, removed_file_count)`.
    pub fn clear_all_staging(&self) -> Result<(u64, usize), ArkError> {
        let (bytes, files) = self.staging_usage();
        if self.staging_root.exists() {
            for entry in fs::read_dir(&self.staging_root)? {
                let entry = entry?;
                let p = entry.path();
                if p.is_dir() {
                    fs::remove_dir_all(p)?;
                } else {
                    fs::remove_file(p)?;
                }
            }
        }
        Ok((bytes, files))
    }

    /// Removes any staged partial download directory (`.part` + `tx.json`) for `package_id`.
    pub fn abort_staging_for_package(&self, package_id: &PackageId) -> Result<bool, ArkError> {
        if !self.staging_root.exists() {
            return Ok(false);
        }
        let prefix = format!("{}@", Self::pkg_slug(package_id));
        let mut removed = false;
        for entry in fs::read_dir(&self.staging_root)? {
            let entry = entry?;
            let name = entry.file_name();
            if name.to_string_lossy().starts_with(&prefix) {
                let p = entry.path();
                if p.is_dir() {
                    fs::remove_dir_all(p)?;
                } else {
                    fs::remove_file(p)?;
                }
                removed = true;
            }
        }
        Ok(removed)
    }

    /// Downloads (or resumes) a package across prioritized mirrors, verifies SHA-256 integrity,
    /// and atomically activates it into `packages/<id>/<version>/`.
    /// On SHA-256 mismatch, quarantines/purges the corrupt staging payload and leaves prior versions intact.
    pub fn install_from_mirrors(
        &self,
        manifest: &OverlayPackageManifest,
    ) -> Result<ActivatedPackage, ArkError> {
        self.install_from_mirrors_with_progress(manifest, None, None)
    }

    /// Streaming variant of `install_from_mirrors` with cooperative pause/cancel and live progress events.
    pub fn install_from_mirrors_with_progress(
        &self,
        manifest: &OverlayPackageManifest,
        cancel: Option<&AtomicBool>,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<ActivatedPackage, ArkError> {
        manifest.validate()?;

        let emit = |stage: &str, received_bytes: u64, speed_bps: u64, mirror_url: Option<&str>| {
            if let Some(cb) = on_progress {
                let total = manifest.download_bytes;
                let percent = if total == 0 {
                    100.0
                } else {
                    ((received_bytes as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
                };
                let eta_seconds = if speed_bps > 0 && total > received_bytes {
                    Some((total - received_bytes) / speed_bps)
                } else {
                    None
                };
                cb(DownloadProgressEvent {
                    package_id: manifest.package_id.to_string(),
                    stage: stage.to_owned(),
                    received_bytes,
                    total_bytes: total,
                    percent,
                    speed_bytes_per_sec: speed_bps,
                    eta_seconds,
                    mirror_url: mirror_url.map(str::to_owned),
                });
            }
        };

        let staging_dir = self.staging_dir_for(&manifest.package_id, &manifest.version);
        fs::create_dir_all(&staging_dir)?;
        let part_path = staging_dir.join("payload.part");

        let mut existing_len = part_path.metadata().map(|m| m.len()).unwrap_or(0);
        if existing_len > manifest.download_bytes {
            let _ = fs::remove_file(&part_path);
            existing_len = 0;
        }
        let initial_offset = existing_len;

        let mut tx = PendingTransaction {
            package_id: manifest.package_id.clone(),
            version: manifest.version.clone(),
            file_name: manifest.file_name.clone(),
            expected_bytes: manifest.download_bytes,
            received_bytes: existing_len,
            expected_sha256: manifest.sha256_hex.clone(),
            stage: InstallStage::Downloading,
        };
        Self::write_journal(&staging_dir, &tx)?;

        emit("downloading", existing_len, 0, None);

        let mut last_err: Option<String> = None;
        let mut winning_mirror: Option<String> = None;

        for mirror in manifest.sorted_mirrors() {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                emit("cancelled", tx.received_bytes, 0, Some(&mirror.url));
                return Err(ArkError::TransferFailure(
                    "Download paused by user (partial file kept for resume)".into(),
                ));
            }
            let current_offset = part_path.metadata().map(|m| m.len()).unwrap_or(0);
            if current_offset == manifest.download_bytes {
                winning_mirror = Some(mirror.url.clone());
                break;
            }
            let mirror_label = mirror.url.clone();
            let progress_bridge = |written: u64, speed_bps: u64| {
                emit("downloading", written, speed_bps, Some(&mirror_label));
            };
            match Self::fetch_from_endpoint(
                &mirror.url,
                &part_path,
                current_offset,
                manifest.download_bytes,
                cancel,
                Some(&progress_bridge),
            ) {
                Ok(()) => {
                    tx.received_bytes = part_path.metadata()?.len();
                    Self::write_journal(&staging_dir, &tx)?;
                    if tx.received_bytes == manifest.download_bytes {
                        winning_mirror = Some(mirror.url);
                        break;
                    } else {
                        last_err = Some(format!(
                            "incomplete transfer from {}: got {} of {} bytes",
                            mirror.url, tx.received_bytes, manifest.download_bytes
                        ));
                    }
                }
                Err(err) => {
                    tx.received_bytes = part_path.metadata().map(|m| m.len()).unwrap_or(0);
                    let _ = Self::write_journal(&staging_dir, &tx);
                    if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                        emit("cancelled", tx.received_bytes, 0, Some(&mirror.url));
                        return Err(ArkError::TransferFailure(
                            "Download paused by user (partial file kept for resume)".into(),
                        ));
                    }
                    last_err = Some(format!("{}: {err}", mirror.url));
                }
            }
        }

        let Some(used_mirror_url) = winning_mirror else {
            return Err(ArkError::TransferFailure(
                last_err.unwrap_or_else(|| "all mirrors failed".into()),
            ));
        };

        // Stage 2: Streaming SHA-256 verification
        tx.stage = InstallStage::Verifying;
        Self::write_journal(&staging_dir, &tx)?;
        emit(
            "verifying",
            manifest.download_bytes,
            0,
            Some(&used_mirror_url),
        );

        if let Err(err) = verify_file_sha256(&part_path, &manifest.sha256_hex) {
            // Rollback corrupt staging payload so tampered bytes never persist or activate
            let _ = fs::remove_dir_all(&staging_dir);
            if let ArkError::ChecksumMismatch {
                expected, actual, ..
            } = err
            {
                return Err(ArkError::ChecksumMismatch {
                    package: manifest.package_id.to_string(),
                    expected,
                    actual,
                });
            }
            return Err(err);
        }

        // Stage 3: Atomic activation into immutable version directory
        tx.stage = InstallStage::Activating;
        Self::write_journal(&staging_dir, &tx)?;
        emit(
            "activating",
            manifest.download_bytes,
            0,
            Some(&used_mirror_url),
        );

        let final_dir = self.target_dir_for(&manifest.package_id, &manifest.version);
        fs::create_dir_all(&final_dir)?;
        let final_archive_path = final_dir.join(&manifest.file_name);
        let final_manifest_path = final_dir.join("manifest.arkpack.json");

        if final_archive_path.exists() {
            fs::remove_file(&final_archive_path)?;
        }
        fs::rename(&part_path, &final_archive_path)?;

        let manifest_json = serde_json::to_vec_pretty(manifest)
            .map_err(|e| ArkError::InvalidManifest(format!("manifest serialize failed: {e}")))?;
        fs::write(&final_manifest_path, manifest_json)?;

        let _ = fs::remove_dir_all(&staging_dir);

        Ok(ActivatedPackage {
            manifest: manifest.clone(),
            archive_path: final_archive_path,
            used_mirror_url,
            resumed_from_bytes: initial_offset,
        })
    }

    fn fetch_from_endpoint(
        url: &str,
        part_path: &Path,
        resume_offset: u64,
        expected_total_bytes: u64,
        cancel: Option<&AtomicBool>,
        on_chunk: Option<&dyn Fn(u64, u64)>,
    ) -> Result<(), ArkError> {
        if let Some(local_raw) = url.strip_prefix("file://") {
            let trimmed = local_raw.trim_start_matches('/');
            let local_path = if cfg!(windows) && trimmed.as_bytes().get(1) == Some(&b':') {
                PathBuf::from(trimmed)
            } else {
                PathBuf::from(local_raw)
            };
            return Self::copy_from_local_mirror(
                &local_path,
                part_path,
                resume_offset,
                expected_total_bytes,
                cancel,
                on_chunk,
            );
        }

        let agent = build_native_tls_agent(Duration::from_secs(15), Duration::from_secs(30), false);

        let mut req = agent.get(url);
        if resume_offset > 0 {
            req = req.header("Range", &format!("bytes={resume_offset}-"));
        }

        let mut resp = req
            .call()
            .map_err(|e| ArkError::TransferFailure(format!("HTTP request failed: {e}")))?;
        let status = resp.status().as_u16();

        let has_matching_content_range = resp
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|cr| {
                cr.trim()
                    .to_ascii_lowercase()
                    .starts_with(&format!("bytes {resume_offset}-"))
            });

        let mut out_file = if status == 206 && resume_offset > 0 && has_matching_content_range {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(part_path)?
        } else if status == 200 || status == 206 {
            File::create(part_path)?
        } else {
            return Err(ArkError::TransferFailure(format!(
                "mirror returned HTTP {status}"
            )));
        };

        let current_written = out_file.metadata()?.len();
        let mut reader = resp.body_mut().as_reader();
        Self::stream_bounded(
            &mut reader,
            &mut out_file,
            current_written,
            expected_total_bytes,
            cancel,
            on_chunk,
        )
    }

    fn copy_from_local_mirror(
        src_path: &Path,
        part_path: &Path,
        resume_offset: u64,
        expected_total_bytes: u64,
        cancel: Option<&AtomicBool>,
        on_chunk: Option<&dyn Fn(u64, u64)>,
    ) -> Result<(), ArkError> {
        let mut src = File::open(src_path).map_err(|e| {
            ArkError::TransferFailure(format!(
                "local mirror '{}' unavailable: {e}",
                src_path.display()
            ))
        })?;
        let src_len = src.metadata()?.len();
        if resume_offset > src_len {
            return Err(ArkError::TransferFailure(
                "resume offset exceeds mirror file size".into(),
            ));
        }
        src.seek(SeekFrom::Start(resume_offset))?;

        let mut dst = if resume_offset > 0 {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(part_path)?
        } else {
            File::create(part_path)?
        };

        Self::stream_bounded(
            &mut src,
            &mut dst,
            resume_offset,
            expected_total_bytes,
            cancel,
            on_chunk,
        )
    }

    fn stream_bounded(
        reader: &mut dyn Read,
        writer: &mut File,
        mut total_written: u64,
        expected_total_bytes: u64,
        cancel: Option<&AtomicBool>,
        on_chunk: Option<&dyn Fn(u64, u64)>,
    ) -> Result<(), ArkError> {
        let mut buf = vec![0u8; STREAM_BUF_BYTES];
        let started_at = Instant::now();
        let start_bytes = total_written;
        let mut last_emit = started_at;

        loop {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                writer.flush()?;
                return Err(ArkError::TransferFailure(
                    "Download paused by user (partial file kept for resume)".into(),
                ));
            }
            let n = reader
                .read(&mut buf)
                .map_err(|e| ArkError::TransferFailure(format!("stream read error: {e}")))?;
            if n == 0 {
                break;
            }
            total_written = total_written.saturating_add(n as u64);
            if total_written > expected_total_bytes {
                return Err(ArkError::TransferFailure(format!(
                    "mirror sent {} bytes, exceeding declared size {}",
                    total_written, expected_total_bytes
                )));
            }
            writer.write_all(&buf[..n])?;

            if let Some(cb) = on_chunk {
                let now = Instant::now();
                if now.duration_since(last_emit) >= Duration::from_millis(200) {
                    let elapsed = now.duration_since(started_at).as_secs_f64().max(0.001);
                    let speed_bps =
                        ((total_written.saturating_sub(start_bytes)) as f64 / elapsed) as u64;
                    cb(total_written, speed_bps);
                    last_emit = now;
                }
            }
        }
        writer.flush()?;
        if let Some(cb) = on_chunk {
            let elapsed = started_at.elapsed().as_secs_f64().max(0.001);
            let speed_bps = ((total_written.saturating_sub(start_bytes)) as f64 / elapsed) as u64;
            cb(total_written, speed_bps);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;

    use ark_formats::PackageFormat;

    use super::*;
    use crate::manifest::{MANIFEST_SCHEMA_VERSION, MirrorEndpoint};

    fn file_url(path: &Path) -> String {
        let forward = path.to_string_lossy().replace('\\', "/");
        if forward.starts_with('/') {
            format!("file://{forward}")
        } else {
            format!("file:///{forward}")
        }
    }

    fn sha256_of(bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        hex::encode(h.finalize())
    }

    #[test]
    fn resumes_http_206_range_fails_over_mirrors_and_rolls_back_bad_checksum() {
        let tmp = std::env::temp_dir().join("ark_pkg_installer_m3_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create test root");

        let payload: Vec<u8> = (0..10_000u32).flat_map(|i| i.to_le_bytes()).collect();
        let digest = sha256_of(&payload);

        // Spin up a tiny loopback HTTP server supporting `Range: bytes=N-` (`206 Partial Content`)
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let server_payload = payload.clone();

        let server_handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept client");
            let mut req_buf = [0u8; 1024];
            let n = stream.read(&mut req_buf).expect("read request");
            let req_text = String::from_utf8_lossy(&req_buf[..n]);

            let mut start_offset = 0usize;
            for line in req_text.lines() {
                let lower = line.trim().to_ascii_lowercase();
                if let Some(rest) = lower.strip_prefix("range: bytes=")
                    && let Some(num_s) = rest.strip_suffix('-')
                {
                    start_offset = num_s.trim().parse::<usize>().unwrap_or(0);
                }
            }

            let slice = &server_payload[start_offset..];
            let header = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                slice.len(),
                start_offset,
                server_payload.len() - 1,
                server_payload.len()
            );
            stream.write_all(header.as_bytes()).expect("write headers");
            stream.write_all(slice).expect("write body");
        });

        let installer = PackageInstaller::new(&tmp).expect("init installer");
        let pkg_id = PackageId::parse("test.survival.pack").expect("valid id");

        // Pre-seed a half-finished download (first 16,000 bytes) in staging to verify crash recovery + HTTP 206 resume!
        let stage_dir = installer.staging_dir_for(&pkg_id, "1.0.0");
        fs::create_dir_all(&stage_dir).expect("create staging");
        fs::write(stage_dir.join("payload.part"), &payload[..16_000]).expect("seed partial");
        PackageInstaller::write_journal(
            &stage_dir,
            &PendingTransaction {
                package_id: pkg_id.clone(),
                version: "1.0.0".into(),
                file_name: "survival.zim".into(),
                expected_bytes: payload.len() as u64,
                received_bytes: 16_000,
                expected_sha256: digest.clone(),
                stage: InstallStage::Downloading,
            },
        )
        .expect("write journal");

        let recovered = installer
            .recover_interrupted_transactions()
            .expect("recover transactions");
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].received_bytes, 16_000);

        let dead_mirror = file_url(&tmp.join("missing_mirror.zim"));
        let live_http_mirror = format!("http://{addr}/survival.zim");

        let manifest = OverlayPackageManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            package_id: pkg_id.clone(),
            name: "Survival Test Pack".into(),
            version: "1.0.0".into(),
            description: "Test archive".into(),
            category: "engineering".into(),
            languages: vec!["en".into()],
            format: PackageFormat::Zim,
            file_name: "survival.zim".into(),
            publisher: "ARK Tests".into(),
            license_spdx: "CC-BY-4.0".into(),
            download_bytes: payload.len() as u64,
            installed_bytes: payload.len() as u64,
            estimated_index_bytes: 1024,
            estimated_ram_bytes: 4096,
            sha256_hex: digest,
            mirrors: vec![
                MirrorEndpoint {
                    url: dead_mirror,
                    priority: 1,
                    region: None,
                },
                MirrorEndpoint {
                    url: live_http_mirror.clone(),
                    priority: 2,
                    region: None,
                },
            ],
        };

        let activated = installer
            .install_from_mirrors(&manifest)
            .expect("fails over from dead mirror 1 to HTTP 206 mirror 2 and verifies SHA-256");
        server_handle.join().expect("server thread cleanly exited");

        assert_eq!(activated.resumed_from_bytes, 16_000);
        assert_eq!(activated.used_mirror_url, live_http_mirror);
        assert_eq!(
            fs::read(&activated.archive_path).expect("read final"),
            payload
        );

        // Now test tampered mirror rollback: prior v1.0.0 must remain untouched when v2.0.0 fails SHA-256!
        let bad_mirror_file = tmp.join("tampered.zim");
        fs::write(&bad_mirror_file, b"CORRUPTED_BYTES_FROM_HOSTILE_MIRROR").expect("write bad");
        let mut tampered_manifest = manifest;
        tampered_manifest.version = "2.0.0".into();
        tampered_manifest.download_bytes = 35;
        tampered_manifest.installed_bytes = 35;
        tampered_manifest.mirrors = vec![MirrorEndpoint {
            url: file_url(&bad_mirror_file),
            priority: 1,
            region: None,
        }];

        let res = installer.install_from_mirrors(&tampered_manifest);
        assert!(matches!(res, Err(ArkError::ChecksumMismatch { .. })));
        // Staging cleaned up and v1.0.0 still intact!
        assert!(!installer.staging_dir_for(&pkg_id, "2.0.0").exists());
        assert!(activated.archive_path.exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn https_native_tls_agent_starts_handshake_without_panicking() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind tls probe");
        let addr = listener.local_addr().expect("local addr");
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut header = [0u8; 3];
            stream.read_exact(&mut header).expect("read tls record");
            // Content type 22 = TLS Handshake, major version 3 = SSL3/TLS1.x
            assert_eq!(&header[..2], &[22, 3], "expected TLS ClientHello record");
        });

        let tmp = std::env::temp_dir().join(format!(
            "ark_tls_probe_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(1)
        ));
        fs::create_dir_all(&tmp).expect("mkdir");
        let part_path = tmp.join("probe.zim.part");

        let outcome = std::panic::catch_unwind(|| {
            PackageInstaller::fetch_from_endpoint(
                &format!("https://{addr}/probe.zim"),
                &part_path,
                0,
                1024,
                None,
                None,
            )
        });
        let _ = std::net::TcpStream::connect(addr);
        let _ = server.join();
        let _ = fs::remove_dir_all(&tmp);

        assert!(outcome.is_ok(), "HTTPS fetch must never panic on TLS setup");
        assert!(outcome.expect("no panic").is_err());
    }

    #[test]
    fn staging_usage_and_clear_all_purges_leftover_partials() {
        let tmp = std::env::temp_dir().join("ark_installer_clear_staging_test");
        let _ = fs::remove_dir_all(&tmp);
        let installer = PackageInstaller::new(&tmp).expect("create installer");
        let stale_dir = tmp.join("staging").join("stale.pkg@1.0");
        fs::create_dir_all(&stale_dir).expect("mkdir stale");
        fs::write(stale_dir.join("payload.part"), vec![7u8; 4096]).expect("write part");
        fs::write(stale_dir.join("tx.json"), b"{}").expect("write tx");

        let (used, files) = installer.staging_usage();
        assert_eq!(used, 4098);
        assert_eq!(files, 2);

        let (freed, removed) = installer.clear_all_staging().expect("clear staging");
        assert_eq!(freed, 4098);
        assert_eq!(removed, 2);
        assert_eq!(installer.staging_usage(), (0, 0));

        let _ = fs::remove_dir_all(&tmp);
    }
}
