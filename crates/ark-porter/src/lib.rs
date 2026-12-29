pub mod bundle;
pub mod lan;
pub mod micro_compiler;
pub mod profile;

pub use bundle::{
    BundleImportReport, BundledFileEntry, BundledPackageEntry, PORTER_BUNDLE_VERSION,
    PORTER_MANIFEST_FILE, PortableBundleManifest, PorterSourceRoots, export_portable_bundle,
    import_portable_bundle, read_bundle_manifest,
};
pub use lan::{
    LocalTransferServer, LocalTransferSessionInfo, LocalTransferStats, detect_primary_lan_ipv4,
    pull_bundle_over_lan,
};
pub use micro_compiler::{
    DEFAULT_MAX_MICRO_ENTRY_BYTES, FileMicroBlockDevice, MicroCompileConfig, MicroCompileReport,
    MicroEntryInput, MicroScreenPreview, compile_entries_to_arkmicro, compile_readers_to_arkmicro,
    html_to_clean_micro_text, preview_esp32_eink_screen, preview_esp32_wifi_portal,
};
pub use profile::{
    AppSeedSpec, PorterBudgetPreview, PorterPackageSpec, PorterSelection, TargetDeviceClass,
    plan_porter_budget,
};

#[cfg(test)]
mod tests {
    use std::fs;

    use ark_packages::OptionalModuleId;
    use ark_types::{ArkError, PackageId, ProfileId};

    use super::*;

    #[test]
    fn budget_planner_enforces_target_device_storage_and_ram_bars() {
        let mut sel = PorterSelection {
            profile_id: ProfileId::parse("mobile.field.pack").expect("profile id"),
            profile_name: "Android Field Pack".into(),
            target_device: TargetDeviceClass::MobileAndroid,
            target_storage_limit_bytes: 2 * 1024 * 1024 * 1024, // 2 GiB bar
            target_ram_limit_bytes: 128 * 1024 * 1024,          // 128 MiB RAM bar
            app_installer: Some(AppSeedSpec {
                target_class: TargetDeviceClass::MobileAndroid,
                file_name: "ark-android-arm64.apk".into(),
                version: "0.1.0".into(),
                size_bytes: 12 * 1024 * 1024,
                source_path: None,
            }),
            enabled_modules: vec![
                OptionalModuleId::FullTextSearch,
                OptionalModuleId::PersonalVault,
                OptionalModuleId::LearnFlashcards,
            ],
            packages: vec![PorterPackageSpec {
                package_id: PackageId::parse("kiwix.mdwiki.en").expect("pkg id"),
                name: "Medicine Wiki".into(),
                version: "2026-04".into(),
                format: "zim".into(),
                license_spdx: "CC-BY-SA-4.0".into(),
                archive_bytes: 900 * 1024 * 1024,
                index_bytes: 80 * 1024 * 1024,
                archive_source_path: None,
                index_source_dir: None,
            }],
            include_prebuilt_indexes: true,
            include_personal_vault: true,
            estimated_vault_bytes: 4 * 1024 * 1024,
            include_learn_progress: true,
            estimated_learn_bytes: 1024 * 1024,
        };

        let ok_preview = plan_porter_budget(&sel);
        assert!(ok_preview.fits_target);
        assert!(ok_preview.storage_meter.within_budget);
        assert!(ok_preview.ram_meter.within_budget);

        // Shrink target storage bar below bundle size -> must flag overflow
        sel.target_storage_limit_bytes = 500 * 1024 * 1024;
        let over_preview = plan_porter_budget(&sel);
        assert!(!over_preview.fits_target);
        assert!(!over_preview.storage_meter.within_budget);
    }

    #[test]
    fn usb_folder_export_and_import_deduplicates_and_detects_tampering() {
        let tmp = std::env::temp_dir().join("ark_porter_usb_bundle_test");
        let _ = fs::remove_dir_all(&tmp);
        let src_dir = tmp.join("host_src");
        let vault_dir = src_dir.join("vault");
        let idx_dir = src_dir.join("idx");
        fs::create_dir_all(&vault_dir).expect("create vault");
        fs::create_dir_all(&idx_dir).expect("create idx");

        let apk_path = src_dir.join("ark-mobile.apk");
        fs::write(&apk_path, b"FAKE_APK_BINARY_PAYLOAD_V1").expect("write apk");
        let zim_path = src_dir.join("survival.zim");
        fs::write(&zim_path, b"ZIM_ARCHIVE_DATA_1234567890").expect("write zim");
        fs::write(idx_dir.join("arkidx.json"), b"{\"ready\":true}").expect("write arkidx");
        fs::write(
            vault_dir.join("water.md"),
            b"# Water Purification\nBoil for 1 min.",
        )
        .expect("write note");
        let learn_db = src_dir.join("learn.sqlite");
        fs::write(&learn_db, b"SQLITE_FSRS_DECK").expect("write learn db");

        let sel = PorterSelection {
            profile_id: ProfileId::parse("usb.expedition").expect("profile id"),
            profile_name: "USB Expedition Ark".into(),
            target_device: TargetDeviceClass::MobileAndroid,
            target_storage_limit_bytes: 64 * 1024 * 1024,
            target_ram_limit_bytes: 256 * 1024 * 1024,
            app_installer: Some(AppSeedSpec {
                target_class: TargetDeviceClass::MobileAndroid,
                file_name: "ark-mobile.apk".into(),
                version: "0.1.0".into(),
                size_bytes: 26,
                source_path: Some(apk_path),
            }),
            enabled_modules: vec![
                OptionalModuleId::FullTextSearch,
                OptionalModuleId::PersonalVault,
                OptionalModuleId::LearnFlashcards,
            ],
            packages: vec![PorterPackageSpec {
                package_id: PackageId::parse("field.survival").expect("pkg id"),
                name: "Survival Manual".into(),
                version: "1.0".into(),
                format: "zim".into(),
                license_spdx: "CC-BY-SA-4.0".into(),
                archive_bytes: 27,
                index_bytes: 14,
                archive_source_path: Some(zim_path),
                index_source_dir: Some(idx_dir),
            }],
            include_prebuilt_indexes: true,
            include_personal_vault: true,
            estimated_vault_bytes: 38,
            include_learn_progress: true,
            estimated_learn_bytes: 16,
        };

        let usb_bundle_dir = tmp.join("usb_stick");
        let manifest = export_portable_bundle(
            &sel,
            &PorterSourceRoots {
                vault_dir: Some(vault_dir),
                learn_sqlite_path: Some(learn_db),
            },
            &usb_bundle_dir,
            true,
        )
        .expect("export bundle");

        assert!(usb_bundle_dir.join("README-INSTALL.html").exists());
        assert_eq!(manifest.all_files().len(), 5);

        // First import onto phone data root copies all 5 files
        let phone_root = tmp.join("phone_data");
        let first = import_portable_bundle(&usb_bundle_dir, &phone_root).expect("first import");
        assert_eq!(first.copied_files, 5);
        assert_eq!(first.skipped_identical_files, 0);
        assert!(first.app_installer_staged_at.expect("staged apk").exists());

        // Second import skips all 5 identical files via SHA-256 deduplication!
        let second = import_portable_bundle(&usb_bundle_dir, &phone_root).expect("second import");
        assert_eq!(second.copied_files, 0);
        assert_eq!(second.skipped_identical_files, 5);
        assert_eq!(second.bytes_saved_by_dedup, manifest.total_bundle_bytes);

        // Tamper with archive on USB and import into fresh target -> must reject with ChecksumMismatch!
        let archived_rel = &manifest.packages[0].archive_file.rel_path;
        fs::write(usb_bundle_dir.join(archived_rel), b"CORRUPTED_ZIM_BYTES")
            .expect("tamper archive");
        let fresh_target = tmp.join("fresh_phone");
        let err = import_portable_bundle(&usb_bundle_dir, &fresh_target)
            .expect_err("must detect SHA-256 mismatch");
        assert!(matches!(err, ArkError::ChecksumMismatch { .. }));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn lan_wifi_pairing_server_enforces_token_and_resumes_http_206_transfers() {
        let tmp = std::env::temp_dir().join("ark_porter_lan_wifi_test");
        let _ = fs::remove_dir_all(&tmp);
        let src_dir = tmp.join("src");
        fs::create_dir_all(&src_dir).expect("create src");

        let payload: Vec<u8> = (0..150_000u32).map(|i| (i % 251) as u8).collect();
        let pkg_path = src_dir.join("encyc.zim");
        fs::write(&pkg_path, &payload).expect("write payload");
        let installer_path = src_dir.join("ark-portable.exe");
        fs::write(&installer_path, b"ARK_PORTABLE_EXE_SEED").expect("write exe");

        let sel = PorterSelection {
            profile_id: ProfileId::parse("lan.phone.sync").expect("profile id"),
            profile_name: "Wi-Fi Phone Sync".into(),
            target_device: TargetDeviceClass::MobileAndroid,
            target_storage_limit_bytes: 32 * 1024 * 1024,
            target_ram_limit_bytes: 256 * 1024 * 1024,
            app_installer: Some(AppSeedSpec {
                target_class: TargetDeviceClass::MobileAndroid,
                file_name: "ark-portable.exe".into(),
                version: "0.1.0".into(),
                size_bytes: 21,
                source_path: Some(installer_path),
            }),
            enabled_modules: vec![OptionalModuleId::FullTextSearch],
            packages: vec![PorterPackageSpec {
                package_id: PackageId::parse("lan.encyc").expect("pkg id"),
                name: "LAN Encyclopedia".into(),
                version: "1.0".into(),
                format: "zim".into(),
                license_spdx: "CC-BY-SA-4.0".into(),
                archive_bytes: payload.len() as u64,
                index_bytes: 0,
                archive_source_path: Some(pkg_path),
                index_source_dir: None,
            }],
            include_prebuilt_indexes: false,
            include_personal_vault: false,
            estimated_vault_bytes: 0,
            include_learn_progress: false,
            estimated_learn_bytes: 0,
        };

        let bundle_dir = tmp.join("staged_bundle");
        let manifest =
            export_portable_bundle(&sel, &PorterSourceRoots::default(), &bundle_dir, true)
                .expect("export staged bundle");

        let mut server =
            LocalTransferServer::start(&bundle_dir, "127.0.0.1:0", None).expect("start LAN server");
        let info = server.info().clone();

        // 1. Unauthorized token must be rejected (403 Forbidden)
        let bad_url = format!(
            "http://127.0.0.1:{}/pair/wrongtoken/manifest.json",
            info.port
        );
        assert!(ureq::get(&bad_url).call().is_err());

        // 2. Authorized mobile bootstrap HTML portal returns 200 OK
        let mut portal_res = ureq::get(&info.pairing_url).call().expect("open portal");
        let portal_html = portal_res.body_mut().read_to_string().expect("read html");
        assert!(portal_html.contains("ARK Porter Wi-Fi Transfer"));
        assert!(portal_html.contains("Download ARK Installer"));

        // 3. Pre-seed a partial .arklan.part file (first 50_000 bytes) to exercise HTTP 206 resume!
        let client_dest = tmp.join("phone_wifi_dest");
        let archive_rel = &manifest.packages[0].archive_file.rel_path;
        let partial_target = client_dest.join(archive_rel).with_extension("arklan.part");
        fs::create_dir_all(partial_target.parent().expect("parent")).expect("create parent");
        fs::write(&partial_target, &payload[..50_000]).expect("seed partial 50 KB");

        let report = pull_bundle_over_lan(&info.pairing_url, &client_dest).expect("pull over LAN");
        assert_eq!(report.copied_files, 2);
        // Only the remaining 100_000 bytes of encyc.zim + 21 bytes of installer should be transferred!
        assert_eq!(report.bytes_copied, 100_000 + 21);

        let stats = server.stats();
        assert_eq!(stats.rejected_unauthorized, 1);
        assert!(stats.requests_served >= 3);

        server.stop();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn compiles_arkmicro_within_sd_budget_and_serves_wifi_portal_and_eink_pages() {
        let tmp = std::env::temp_dir().join("ark_micro_compiler_esp32_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create tmp");

        let entries = vec![
            MicroEntryInput {
                slug: "first-aid/tourniquet".into(),
                title: "Полевой жгут и остановка кровотечения".into(),
                html_or_text_body: "<h1>Остановка кровотечения</h1><p>Наложите жгут выше раны и запишите время. См. также [[Water Purification]].</p>".into(),
            },
            MicroEntryInput {
                slug: "survival/water".into(),
                title: "Water Purification".into(),
                html_or_text_body: "<h1>Water Purification</h1><ul><li>Filter sediment through cloth.</li><li>Boil water vigorously for at least 60 seconds.</li></ul>".into(),
            },
        ];

        let out_file = tmp.join("pocket-ark.arkmicro");
        let report = compile_entries_to_arkmicro(
            &entries,
            &MicroCompileConfig {
                sd_budget_bytes: 16 * 1024,
                max_entry_uncompressed_bytes: 8 * 1024,
                max_entries: 100,
            },
            &out_file,
        )
        .expect("compile .arkmicro");

        assert_eq!(report.entry_count, 2);
        assert!(report.budget_meter.within_budget);

        // 1. Verify ESP32 Pocket Wi-Fi Captive Portal Cyrillic search & article WikiLink rendering
        let (status_dir, html_dir) =
            preview_esp32_wifi_portal(&out_file, "/?q=кровотечения").expect("search portal");
        assert_eq!(status_dir, 200);
        assert!(html_dir.contains("Полевой жгут"));

        let (status_art, html_art) =
            preview_esp32_wifi_portal(&out_file, "/a/Water%20Purification")
                .expect("lookup by title alias");
        assert_eq!(status_art, 200);
        assert!(html_art.contains("Boil water vigorously"));

        // 2. Verify ESP32 Standalone E-Ink Screen Paginator + CRC32 check
        let screen = preview_esp32_eink_screen(&out_file, "first-aid-tourniquet", 28, 3, 0)
            .expect("paginate for e-ink");
        assert!(screen.total_pages >= 1);
        assert!(screen.page_text.contains("Остановка"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
