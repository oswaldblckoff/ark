use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ark_packages::OptionalModuleId;
use ark_types::{ArkError, PackageId, ProfileId, ResourceMode};
use ark_vfs::VirtualPath;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::profile::{PorterSelection, TargetDeviceClass, plan_porter_budget};

pub const PORTER_MANIFEST_FILE: &str = "ark-porter-manifest.json";
pub const PORTER_BUNDLE_VERSION: u32 = 1;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundledFileEntry {
    pub rel_path: String,
    pub size_bytes: u64,
    pub sha256_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundledPackageEntry {
    pub package_id: PackageId,
    pub name: String,
    pub version: String,
    pub format: String,
    pub license_spdx: String,
    pub archive_file: BundledFileEntry,
    pub index_files: Vec<BundledFileEntry>,
}

/// Self-describing, checksum-verified portable bundle manifest (`ark-porter-manifest.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortableBundleManifest {
    pub bundle_version: u32,
    pub created_at_unix_secs: u64,
    pub profile_id: ProfileId,
    pub profile_name: String,
    pub target_device: TargetDeviceClass,
    pub recommended_resource_mode: ResourceMode,
    pub enabled_modules: Vec<OptionalModuleId>,
    pub app_installer: Option<BundledFileEntry>,
    pub packages: Vec<BundledPackageEntry>,
    pub vault_files: Vec<BundledFileEntry>,
    pub learn_files: Vec<BundledFileEntry>,
    pub total_bundle_bytes: u64,
}

impl PortableBundleManifest {
    /// Returns a flat list of every verifiable file entry referenced in this bundle.
    pub fn all_files(&self) -> Vec<&BundledFileEntry> {
        let mut out = Vec::new();
        if let Some(app) = &self.app_installer {
            out.push(app);
        }
        for pkg in &self.packages {
            out.push(&pkg.archive_file);
            for idx in &pkg.index_files {
                out.push(idx);
            }
        }
        for v in &self.vault_files {
            out.push(v);
        }
        for l in &self.learn_files {
            out.push(l);
        }
        out
    }
}

/// Optional host paths for personal Vault and Learn databases during bundle export.
#[derive(Debug, Default, Clone)]
pub struct PorterSourceRoots {
    pub vault_dir: Option<PathBuf>,
    pub learn_sqlite_path: Option<PathBuf>,
}

/// Result summary returned after importing a portable bundle onto a target device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleImportReport {
    pub profile_id: ProfileId,
    pub profile_name: String,
    pub target_device: TargetDeviceClass,
    pub recommended_resource_mode: ResourceMode,
    pub enabled_modules: Vec<OptionalModuleId>,
    pub copied_files: usize,
    pub skipped_identical_files: usize,
    pub bytes_copied: u64,
    pub bytes_saved_by_dedup: u64,
    pub imported_packages: Vec<PackageId>,
    pub app_installer_staged_at: Option<PathBuf>,
}

pub(crate) fn sanitize_slug(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub(crate) fn hash_file_sha256(path: &Path) -> Result<(u64, String), ArkError> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    let mut total = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((total, hex::encode(hasher.finalize())))
}

fn stream_copy_and_hash(src: &Path, dst: &Path) -> Result<(u64, String), ArkError> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let part_path = dst.with_extension("arkpart");
    let mut reader = File::open(src)?;
    let mut writer = File::create(&part_path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    let mut total = 0u64;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    writer.flush()?;
    drop(writer);
    fs::rename(&part_path, dst)?;
    Ok((total, hex::encode(hasher.finalize())))
}

fn stream_copy_verify(
    src: &Path,
    dst: &Path,
    expected_sha256: &str,
    label: &str,
) -> Result<u64, ArkError> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let part_path = dst.with_extension("arkimport.part");
    let mut reader = File::open(src)?;
    let mut writer = File::create(&part_path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    let mut total = 0u64;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    writer.flush()?;
    drop(writer);

    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        let _ = fs::remove_file(&part_path);
        return Err(ArkError::ChecksumMismatch {
            package: label.to_owned(),
            expected: expected_sha256.to_owned(),
            actual,
        });
    }
    fs::rename(&part_path, dst)?;
    Ok(total)
}

fn export_directory_recursive(
    src_root: &Path,
    current_dir: &Path,
    bundle_root: &Path,
    bundle_prefix: &str,
    entries: &mut Vec<BundledFileEntry>,
) -> Result<u64, ArkError> {
    if !current_dir.exists() {
        return Ok(0);
    }
    let mut copied_bytes = 0u64;
    let mut dir_items: Vec<_> = fs::read_dir(current_dir)?.collect::<Result<Vec<_>, _>>()?;
    dir_items.sort_by_key(|e| e.file_name());

    for item in dir_items {
        let name = item.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.')
            || name_str.ends_with("-wal")
            || name_str.ends_with("-shm")
            || name_str.ends_with(".lock")
            || name_str == "learn.sqlite"
        {
            continue;
        }
        let full = item.path();
        let meta = item.metadata()?;
        if meta.is_dir() {
            copied_bytes = copied_bytes.saturating_add(export_directory_recursive(
                src_root,
                &full,
                bundle_root,
                bundle_prefix,
                entries,
            )?);
        } else if meta.is_file() {
            let rel = full
                .strip_prefix(src_root)
                .map_err(|e| ArkError::TransferFailure(e.to_string()))?;
            let rel_slash = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            let vpath = VirtualPath::parse(&format!("{bundle_prefix}/{rel_slash}"))?;
            let dst = bundle_root.join(vpath.as_str());
            let (size_bytes, sha256_hex) = stream_copy_and_hash(&full, &dst)?;
            copied_bytes = copied_bytes.saturating_add(size_bytes);
            entries.push(BundledFileEntry {
                rel_path: vpath.as_str().to_owned(),
                size_bytes,
                sha256_hex,
            });
        }
    }
    Ok(copied_bytes)
}

fn render_offline_bootstrap_html(manifest: &PortableBundleManifest) -> String {
    let app_section = if let Some(app) = &manifest.app_installer {
        format!(
            r#"<div class="box"><h2>1. Install ARK Application</h2><p>This portable bundle includes the ARK installer binary (<code>{}</code>, {:.1} MB).</p><a class="btn" href="{}">Download / Run ARK Installer</a></div>"#,
            app.rel_path,
            app.size_bytes as f64 / (1024.0 * 1024.0),
            app.rel_path
        )
    } else {
        r#"<div class="box"><h2>1. Open ARK</h2><p>Open your installed ARK application and choose <b>Porter &rarr; Import Portable Bundle</b>.</p></div>"#
            .to_owned()
    };

    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>ARK Portable Bundle · {name}</title>
<style>
  body {{ margin:0; padding:32px 20px; background:#EFEBD8; color:#2A2428; font:15px/1.55 system-ui,sans-serif; }}
  main {{ max-width:680px; margin:0 auto; }}
  .box {{ background:#FAF8F0; border:1px solid #D8D1B8; border-radius:14px; padding:18px 20px; margin-top:16px; }}
  .btn {{ display:inline-block; margin-top:8px; background:#2A2428; color:#EFEBD8; text-decoration:none; padding:10px 16px; border-radius:10px; font-weight:600; }}
  code {{ background:#E7E2CA; padding:2px 6px; border-radius:6px; }}
</style>
</head>
<body>
<main>
  <h1>ARK Portable Knowledge Bundle</h1>
  <p>Profile: <b>{name}</b> &middot; Packages: <b>{pkg_count}</b> &middot; Total Verified Size: <b>{mb:.1} MB</b></p>
  {app_section}
  <div class="box">
    <h2>2. Import Knowledge &amp; Modules</h2>
    <p>Point ARK Porter to this folder (<code>ark-porter-manifest.json</code>). Every archive, search index, and note will be verified by SHA-256 before activation.</p>
  </div>
</main>
</body>
</html>
"#,
        name = manifest.profile_name,
        pkg_count = manifest.packages.len(),
        mb = manifest.total_bundle_bytes as f64 / (1024.0 * 1024.0),
        app_section = app_section,
    )
}

/// Exports a complete, self-seeding portable ARK bundle ("Program + Modules + Databases + Indexes + Personal Vault")
/// to a USB drive, SD card, or staging directory for LAN Wi-Fi transfer.
pub fn export_portable_bundle(
    selection: &PorterSelection,
    sources: &PorterSourceRoots,
    dest_bundle_dir: impl AsRef<Path>,
    enforce_budget: bool,
) -> Result<PortableBundleManifest, ArkError> {
    let preview = plan_porter_budget(selection);
    if enforce_budget && !preview.storage_meter.within_budget {
        return Err(ArkError::BudgetExceeded {
            dimension: "porter_target_storage",
            required: preview.total_bundle_bytes,
            limit: selection.target_storage_limit_bytes,
        });
    }
    if enforce_budget && !preview.ram_meter.within_budget {
        return Err(ArkError::BudgetExceeded {
            dimension: "porter_target_ram",
            required: preview.estimated_target_ram_bytes,
            limit: selection.target_ram_limit_bytes,
        });
    }

    let bundle_root = dest_bundle_dir.as_ref();
    fs::create_dir_all(bundle_root)?;

    let mut actual_total_bytes = 0u64;

    // 1. Optional ARK application binary/installer ("transfer not only databases, but the program too")
    let app_installer = if let Some(app_spec) = &selection.app_installer {
        let src_path = app_spec.source_path.as_ref().ok_or_else(|| {
            ArkError::TransferFailure(format!(
                "app installer '{}' has no local source_path",
                app_spec.file_name
            ))
        })?;
        let clean_name = sanitize_slug(&app_spec.file_name);
        let vpath = VirtualPath::parse(&format!("app/{clean_name}"))?;
        let dst = bundle_root.join(vpath.as_str());
        let (size_bytes, sha256_hex) = stream_copy_and_hash(src_path, &dst)?;
        actual_total_bytes = actual_total_bytes.saturating_add(size_bytes);
        Some(BundledFileEntry {
            rel_path: vpath.as_str().to_owned(),
            size_bytes,
            sha256_hex,
        })
    } else {
        None
    };

    // 2. Selected Knowledge Packages + Optional Pre-built .arkidx Tantivy Indexes
    let mut bundled_packages = Vec::new();
    for pkg in &selection.packages {
        let src_path = pkg.archive_source_path.as_ref().ok_or_else(|| {
            ArkError::TransferFailure(format!(
                "package '{}' has no local archive_source_path to export",
                pkg.package_id
            ))
        })?;
        let slug = sanitize_slug(pkg.package_id.as_str());
        let file_name = src_path
            .file_name()
            .map(|n| sanitize_slug(&n.to_string_lossy()))
            .unwrap_or_else(|| format!("{slug}.dat"));

        if src_path.is_dir() {
            // Directory-backed package (e.g. Markdown bundle): pack directory contents into packages/<slug>/...
            let mut dir_entries = Vec::new();
            let bytes = export_directory_recursive(
                src_path,
                src_path,
                bundle_root,
                &format!("packages/{slug}"),
                &mut dir_entries,
            )?;
            actual_total_bytes = actual_total_bytes.saturating_add(bytes);
            if let Some(primary) = dir_entries.first().cloned() {
                bundled_packages.push(BundledPackageEntry {
                    package_id: pkg.package_id.clone(),
                    name: pkg.name.clone(),
                    version: pkg.version.clone(),
                    format: pkg.format.clone(),
                    license_spdx: pkg.license_spdx.clone(),
                    archive_file: primary,
                    index_files: dir_entries.into_iter().skip(1).collect(),
                });
            }
            continue;
        }

        let vpath = VirtualPath::parse(&format!("packages/{slug}/{file_name}"))?;
        let dst = bundle_root.join(vpath.as_str());
        let (size_bytes, sha256_hex) = stream_copy_and_hash(src_path, &dst)?;
        actual_total_bytes = actual_total_bytes.saturating_add(size_bytes);

        let mut index_files = Vec::new();
        if selection.include_prebuilt_indexes
            && let Some(idx_dir) = &pkg.index_source_dir
            && idx_dir.exists()
        {
            let idx_bytes = export_directory_recursive(
                idx_dir,
                idx_dir,
                bundle_root,
                &format!("indexes/{slug}"),
                &mut index_files,
            )?;
            actual_total_bytes = actual_total_bytes.saturating_add(idx_bytes);
        }

        bundled_packages.push(BundledPackageEntry {
            package_id: pkg.package_id.clone(),
            name: pkg.name.clone(),
            version: pkg.version.clone(),
            format: pkg.format.clone(),
            license_spdx: pkg.license_spdx.clone(),
            archive_file: BundledFileEntry {
                rel_path: vpath.as_str().to_owned(),
                size_bytes,
                sha256_hex,
            },
            index_files,
        });
    }

    // 3. Personal Markdown Vault & Web Clips
    let mut vault_files = Vec::new();
    if selection.include_personal_vault
        && let Some(vault_dir) = &sources.vault_dir
        && vault_dir.exists()
    {
        let vbytes = export_directory_recursive(
            vault_dir,
            vault_dir,
            bundle_root,
            "vault",
            &mut vault_files,
        )?;
        actual_total_bytes = actual_total_bytes.saturating_add(vbytes);
    }

    // 4. ARK Learn (FSRS Flashcards & Courses SQLite snapshot)
    let mut learn_files = Vec::new();
    if selection.include_learn_progress
        && let Some(learn_db) = &sources.learn_sqlite_path
        && learn_db.exists()
    {
        let vpath = VirtualPath::parse("learn/learn.sqlite")?;
        let dst = bundle_root.join(vpath.as_str());
        let (size_bytes, sha256_hex) = stream_copy_and_hash(learn_db, &dst)?;
        actual_total_bytes = actual_total_bytes.saturating_add(size_bytes);
        learn_files.push(BundledFileEntry {
            rel_path: vpath.as_str().to_owned(),
            size_bytes,
            sha256_hex,
        });
    }

    let created_at_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let manifest = PortableBundleManifest {
        bundle_version: PORTER_BUNDLE_VERSION,
        created_at_unix_secs,
        profile_id: selection.profile_id.clone(),
        profile_name: selection.profile_name.clone(),
        target_device: selection.target_device,
        recommended_resource_mode: preview.recommended_mode,
        enabled_modules: selection.enabled_modules.clone(),
        app_installer,
        packages: bundled_packages,
        vault_files,
        learn_files,
        total_bundle_bytes: actual_total_bytes,
    };

    let manifest_json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| ArkError::InvalidManifest(e.to_string()))?;
    let manifest_tmp = bundle_root.join("ark-porter-manifest.json.tmp");
    fs::write(&manifest_tmp, &manifest_json)?;
    fs::rename(&manifest_tmp, bundle_root.join(PORTER_MANIFEST_FILE))?;

    let bootstrap_html = render_offline_bootstrap_html(&manifest);
    fs::write(bundle_root.join("README-INSTALL.html"), bootstrap_html)?;

    Ok(manifest)
}

/// Reads and validates `ark-porter-manifest.json` from a bundle directory.
pub fn read_bundle_manifest(
    bundle_dir: impl AsRef<Path>,
) -> Result<PortableBundleManifest, ArkError> {
    let path = bundle_dir.as_ref().join(PORTER_MANIFEST_FILE);
    let raw = fs::read_to_string(&path).map_err(|e| {
        ArkError::InvalidManifest(format!("unable to read {}: {e}", path.display()))
    })?;
    let manifest: PortableBundleManifest =
        serde_json::from_str(&raw).map_err(|e| ArkError::InvalidManifest(e.to_string()))?;
    if manifest.bundle_version != PORTER_BUNDLE_VERSION {
        return Err(ArkError::UnsupportedFormat {
            format: "ark-porter-bundle",
            detail: format!("unsupported bundle_version {}", manifest.bundle_version),
        });
    }
    // Validate every path upfront against directory traversal before touching disk
    for entry in manifest.all_files() {
        let _ = VirtualPath::parse(&entry.rel_path)?;
    }
    Ok(manifest)
}

/// Imports a verified portable bundle into a target device's ARK data root,
/// automatically deduplicating identical files by size + SHA-256.
pub fn import_portable_bundle(
    bundle_dir: impl AsRef<Path>,
    dest_data_root: impl AsRef<Path>,
) -> Result<BundleImportReport, ArkError> {
    let src_root = bundle_dir.as_ref();
    let dst_root = dest_data_root.as_ref();
    let manifest = read_bundle_manifest(src_root)?;
    fs::create_dir_all(dst_root)?;

    let mut copied_files = 0usize;
    let mut skipped_identical_files = 0usize;
    let mut bytes_copied = 0u64;
    let mut bytes_saved_by_dedup = 0u64;

    let mut transfer_entry =
        |entry: &BundledFileEntry, target_rel: &str| -> Result<PathBuf, ArkError> {
            let clean_src = VirtualPath::parse(&entry.rel_path)?;
            let clean_dst = VirtualPath::parse(target_rel)?;
            let src_file = src_root.join(clean_src.as_str());
            let dst_file = dst_root.join(clean_dst.as_str());

            if !src_file.exists() {
                return Err(ArkError::EntryNotFound {
                    package: manifest.profile_id.to_string(),
                    path: clean_src.as_str().to_owned(),
                });
            }

            if let Ok(meta) = fs::metadata(&dst_file)
                && meta.is_file()
                && meta.len() == entry.size_bytes
                && let Ok((_, existing_hash)) = hash_file_sha256(&dst_file)
                && existing_hash.eq_ignore_ascii_case(&entry.sha256_hex)
            {
                skipped_identical_files += 1;
                bytes_saved_by_dedup = bytes_saved_by_dedup.saturating_add(entry.size_bytes);
                return Ok(dst_file);
            }

            let written =
                stream_copy_verify(&src_file, &dst_file, &entry.sha256_hex, clean_src.as_str())?;
            copied_files += 1;
            bytes_copied = bytes_copied.saturating_add(written);
            Ok(dst_file)
        };

    let app_installer_staged_at = if let Some(app) = &manifest.app_installer {
        Some(transfer_entry(
            app,
            &format!("porter-installers/{}", app.rel_path),
        )?)
    } else {
        None
    };

    let mut imported_packages = Vec::new();
    for pkg in &manifest.packages {
        let _ = transfer_entry(&pkg.archive_file, &pkg.archive_file.rel_path)?;
        for idx in &pkg.index_files {
            let _ = transfer_entry(idx, &idx.rel_path)?;
        }
        imported_packages.push(pkg.package_id.clone());
    }

    for v in &manifest.vault_files {
        let _ = transfer_entry(v, &v.rel_path)?;
    }

    for l in &manifest.learn_files {
        // Place learn.sqlite inside vault/learn.sqlite matching ArkEngine::open_with_data_dir
        let target_rel = if l.rel_path == "learn/learn.sqlite" {
            "vault/learn.sqlite"
        } else {
            l.rel_path.as_str()
        };
        let _ = transfer_entry(l, target_rel)?;
    }

    // Persist profile lockfile receipt inside target data root
    let profiles_dir = dst_root.join("profiles");
    fs::create_dir_all(&profiles_dir)?;
    let receipt_name = format!("{}.json", sanitize_slug(manifest.profile_id.as_str()));
    let receipt_json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| ArkError::InvalidManifest(e.to_string()))?;
    fs::write(profiles_dir.join(receipt_name), receipt_json)?;

    Ok(BundleImportReport {
        profile_id: manifest.profile_id,
        profile_name: manifest.profile_name,
        target_device: manifest.target_device,
        recommended_resource_mode: manifest.recommended_resource_mode,
        enabled_modules: manifest.enabled_modules,
        copied_files,
        skipped_identical_files,
        bytes_copied,
        bytes_saved_by_dedup,
        imported_packages,
        app_installer_staged_at,
    })
}
