use std::collections::HashSet;
use std::path::PathBuf;

use ark_packages::OptionalModuleId;
use ark_types::{BudgetMeter, PackageId, ProfileId, ResourceMode};
use serde::{Deserialize, Serialize};

/// Target device class governing baseline memory ceilings and installer payload recommendations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetDeviceClass {
    Desktop,
    MobileAndroid,
    MobileIos,
    UsbPortable,
    Esp32Micro,
}

impl TargetDeviceClass {
    pub fn baseline_ram_bytes(self) -> u64 {
        match self {
            Self::Desktop | Self::UsbPortable => 32 * 1024 * 1024,
            Self::MobileAndroid | Self::MobileIos => 24 * 1024 * 1024,
            Self::Esp32Micro => 48 * 1024, // 48 KiB SRAM budget for #![no_std] .arkmicro runtime
        }
    }

    pub fn recommended_resource_mode(self, ram_limit_bytes: u64) -> ResourceMode {
        match self {
            Self::Esp32Micro => ResourceMode::Eco,
            Self::MobileAndroid | Self::MobileIos => {
                if ram_limit_bytes <= 256 * 1024 * 1024 {
                    ResourceMode::Eco
                } else {
                    ResourceMode::Balanced
                }
            }
            Self::Desktop | Self::UsbPortable => {
                if ram_limit_bytes >= 768 * 1024 * 1024 {
                    ResourceMode::Performance
                } else if ram_limit_bytes <= 192 * 1024 * 1024 {
                    ResourceMode::Eco
                } else {
                    ResourceMode::Balanced
                }
            }
        }
    }
}

/// Optional ARK application binary/installer bundled directly into a Porter transfer
/// so the receiving device needs zero internet access even if ARK is not installed yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSeedSpec {
    pub target_class: TargetDeviceClass,
    pub file_name: String,
    pub version: String,
    pub size_bytes: u64,
    pub source_path: Option<PathBuf>,
}

/// Knowledge package candidate selected via checkboxes in ARK Porter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PorterPackageSpec {
    pub package_id: PackageId,
    pub name: String,
    pub version: String,
    pub format: String,
    pub license_spdx: String,
    pub archive_bytes: u64,
    pub index_bytes: u64,
    pub archive_source_path: Option<PathBuf>,
    pub index_source_dir: Option<PathBuf>,
}

/// User-configured transfer profile ("Program + Modules + Databases + Personal Knowledge")
/// measured live against the target device's storage and RAM budget bars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PorterSelection {
    pub profile_id: ProfileId,
    pub profile_name: String,
    pub target_device: TargetDeviceClass,
    pub target_storage_limit_bytes: u64,
    pub target_ram_limit_bytes: u64,
    pub app_installer: Option<AppSeedSpec>,
    pub enabled_modules: Vec<OptionalModuleId>,
    pub packages: Vec<PorterPackageSpec>,
    pub include_prebuilt_indexes: bool,
    pub include_personal_vault: bool,
    pub estimated_vault_bytes: u64,
    pub include_learn_progress: bool,
    pub estimated_learn_bytes: u64,
}

/// Itemized budget report driving ARK Porter's game-graphics-style target capacity meters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PorterBudgetPreview {
    pub app_installer_bytes: u64,
    pub packages_bytes: u64,
    pub prebuilt_indexes_bytes: u64,
    pub personal_data_bytes: u64,
    pub modules_disk_overhead_bytes: u64,
    pub total_bundle_bytes: u64,
    pub estimated_target_ram_bytes: u64,
    pub recommended_mode: ResourceMode,
    pub storage_meter: BudgetMeter,
    pub ram_meter: BudgetMeter,
    pub fits_target: bool,
    pub warnings: Vec<String>,
}

/// Calculates exact disk and RAM meters for a target device transfer profile.
pub fn plan_porter_budget(selection: &PorterSelection) -> PorterBudgetPreview {
    let mut warnings = Vec::new();
    let app_installer_bytes = selection
        .app_installer
        .as_ref()
        .map_or(0, |app| app.size_bytes);

    if let Some(app) = &selection.app_installer
        && app.target_class != selection.target_device
    {
        warnings.push(format!(
            "Selected app installer targets {:?}, while profile target device is {:?}.",
            app.target_class, selection.target_device
        ));
    }

    let mut seen_pkgs = HashSet::new();
    let mut packages_bytes = 0u64;
    let mut prebuilt_indexes_bytes = 0u64;

    let include_idx = selection.include_prebuilt_indexes
        && selection.target_device != TargetDeviceClass::Esp32Micro;

    for pkg in &selection.packages {
        if !seen_pkgs.insert(pkg.package_id.clone()) {
            continue;
        }
        packages_bytes = packages_bytes.saturating_add(pkg.archive_bytes);
        if include_idx {
            prebuilt_indexes_bytes = prebuilt_indexes_bytes.saturating_add(pkg.index_bytes);
        }
    }

    let mut seen_mods = HashSet::new();
    let mut modules_disk_overhead_bytes = 0u64;
    let mut estimated_target_ram_bytes = selection.target_device.baseline_ram_bytes();

    if selection.target_device != TargetDeviceClass::Esp32Micro {
        for &module in &selection.enabled_modules {
            if seen_mods.insert(module) {
                let preset = module.preset();
                modules_disk_overhead_bytes =
                    modules_disk_overhead_bytes.saturating_add(preset.disk_overhead_bytes);
                estimated_target_ram_bytes =
                    estimated_target_ram_bytes.saturating_add(preset.ram_overhead_bytes);
            }
        }
    } else if !selection.enabled_modules.is_empty() {
        warnings.push(
            "ESP32 micro targets run the #![no_std] .arkmicro portal and ignore desktop/mobile runtime modules."
                .into(),
        );
    }

    let mut personal_data_bytes = 0u64;
    if selection.include_personal_vault {
        personal_data_bytes = personal_data_bytes.saturating_add(selection.estimated_vault_bytes);
    }
    if selection.include_learn_progress {
        personal_data_bytes = personal_data_bytes.saturating_add(selection.estimated_learn_bytes);
    }

    if matches!(
        selection.target_device,
        TargetDeviceClass::MobileAndroid | TargetDeviceClass::MobileIos
    ) && seen_mods.contains(&OptionalModuleId::FullTextSearch)
        && !selection.include_prebuilt_indexes
        && !selection.packages.is_empty()
    {
        warnings.push(
            "Pre-built .arkidx indexes are unchecked: the mobile device will need to index archives on-device, consuming battery."
                .into(),
        );
    }

    let manifest_overhead_bytes = 32 * 1024;
    let total_bundle_bytes = app_installer_bytes
        .saturating_add(packages_bytes)
        .saturating_add(prebuilt_indexes_bytes)
        .saturating_add(personal_data_bytes)
        .saturating_add(modules_disk_overhead_bytes)
        .saturating_add(manifest_overhead_bytes);

    let storage_meter =
        BudgetMeter::compute(total_bundle_bytes, selection.target_storage_limit_bytes);
    let ram_meter =
        BudgetMeter::compute(estimated_target_ram_bytes, selection.target_ram_limit_bytes);

    if !storage_meter.within_budget {
        warnings.push(format!(
            "Bundle size ({} MiB) exceeds target storage limit ({} MiB).",
            total_bundle_bytes / (1024 * 1024),
            selection.target_storage_limit_bytes / (1024 * 1024)
        ));
    }
    if !ram_meter.within_budget {
        warnings.push(format!(
            "Active module RAM ceiling ({} KiB) exceeds target RAM limit ({} KiB).",
            estimated_target_ram_bytes / 1024,
            selection.target_ram_limit_bytes / 1024
        ));
    }

    let fits_target = storage_meter.within_budget && ram_meter.within_budget;
    let recommended_mode = selection
        .target_device
        .recommended_resource_mode(selection.target_ram_limit_bytes);

    PorterBudgetPreview {
        app_installer_bytes,
        packages_bytes,
        prebuilt_indexes_bytes,
        personal_data_bytes,
        modules_disk_overhead_bytes,
        total_bundle_bytes,
        estimated_target_ram_bytes,
        recommended_mode,
        storage_meter,
        ram_meter,
        fits_target,
        warnings,
    }
}
