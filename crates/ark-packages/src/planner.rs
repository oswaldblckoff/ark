use std::collections::HashSet;

use ark_types::{BudgetMeter, BudgetReport, PackageId, ResourceBudget};
use serde::{Deserialize, Serialize};

use crate::manifest::OverlayPackageManifest;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionalModuleId {
    FullTextSearch,
    KnowledgeGraph,
    OfflineMaps,
    PersonalVault,
    LearnFlashcards,
    OfflineToolbox,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleSelectionPreset {
    pub id: OptionalModuleId,
    pub display_name: String,
    pub disk_overhead_bytes: u64,
    pub ram_overhead_bytes: u64,
}

impl OptionalModuleId {
    pub fn preset(self) -> ModuleSelectionPreset {
        match self {
            Self::FullTextSearch => ModuleSelectionPreset {
                id: self,
                display_name: "Hybrid Full-Text Search (Tantivy)".into(),
                disk_overhead_bytes: 4 * 1024 * 1024,
                ram_overhead_bytes: 36 * 1024 * 1024,
            },
            Self::KnowledgeGraph => ModuleSelectionPreset {
                id: self,
                display_name: "Knowledge Graph & Link Discovery".into(),
                disk_overhead_bytes: 8 * 1024 * 1024,
                ram_overhead_bytes: 32 * 1024 * 1024,
            },
            Self::OfflineMaps => ModuleSelectionPreset {
                id: self,
                display_name: "Vector Offline Maps Engine (PMTiles)".into(),
                disk_overhead_bytes: 12 * 1024 * 1024,
                ram_overhead_bytes: 64 * 1024 * 1024,
            },
            Self::PersonalVault => ModuleSelectionPreset {
                id: self,
                display_name: "Personal Markdown Vault & Web Clipper".into(),
                disk_overhead_bytes: 2 * 1024 * 1024,
                ram_overhead_bytes: 16 * 1024 * 1024,
            },
            Self::LearnFlashcards => ModuleSelectionPreset {
                id: self,
                display_name: "ARK Learn (FSRS Flashcards & Courses)".into(),
                disk_overhead_bytes: 2 * 1024 * 1024,
                ram_overhead_bytes: 12 * 1024 * 1024,
            },
            Self::OfflineToolbox => ModuleSelectionPreset {
                id: self,
                display_name: "ARK Toolbox (Calculators, Converters, Encoders)".into(),
                disk_overhead_bytes: 2 * 1024 * 1024,
                ram_overhead_bytes: 8 * 1024 * 1024,
            },
        }
    }
}

/// Complete pre-flight calculation driving ARK's game-settings-style Resource Configurator bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallationPlan {
    pub packages_to_install: Vec<PackageId>,
    pub already_installed: Vec<PackageId>,
    pub enabled_modules: Vec<OptionalModuleId>,
    pub total_download_bytes: u64,
    pub projected_persistent_bytes: u64,
    pub peak_staging_bytes: u64,
    pub estimated_peak_ram_bytes: u64,
    pub budget_report: BudgetReport,
    pub can_proceed: bool,
    pub warnings: Vec<String>,
}

const CORE_BASELINE_RAM_BYTES: u64 = 32 * 1024 * 1024;

/// Computes exact download, permanent disk, temporary staging, and peak RAM budgets
/// for a user's selected checkboxes before committing to any transfer.
pub fn plan_installation_budget(
    already_installed_ids: &HashSet<PackageId>,
    currently_used_disk_bytes: u64,
    selected_packages: &[OverlayPackageManifest],
    selected_modules: &[OptionalModuleId],
    build_search_indexes: bool,
    budget: &ResourceBudget,
    background_jobs_allowed: bool,
) -> InstallationPlan {
    let mut packages_to_install = Vec::new();
    let mut already_installed = Vec::new();
    let mut seen_pkg = HashSet::new();

    let mut total_download_bytes = 0u64;
    let mut added_persistent_bytes = 0u64;
    let mut peak_staging_bytes = 0u64;

    let include_idx =
        build_search_indexes || selected_modules.contains(&OptionalModuleId::FullTextSearch);

    for manifest in selected_packages {
        if !seen_pkg.insert(manifest.package_id.clone()) {
            continue;
        }
        if already_installed_ids.contains(&manifest.package_id) {
            already_installed.push(manifest.package_id.clone());
            continue;
        }
        packages_to_install.push(manifest.package_id.clone());
        total_download_bytes = total_download_bytes.saturating_add(manifest.download_bytes);
        added_persistent_bytes = added_persistent_bytes.saturating_add(manifest.installed_bytes);
        if include_idx {
            added_persistent_bytes =
                added_persistent_bytes.saturating_add(manifest.estimated_index_bytes);
        }
        // Sequential staging needs temporary disk space for at least the largest incoming archive.
        peak_staging_bytes = peak_staging_bytes.max(manifest.download_bytes);
    }

    let mut unique_modules = Vec::new();
    let mut seen_mod = HashSet::new();
    let mut estimated_peak_ram_bytes = CORE_BASELINE_RAM_BYTES;

    for &m in selected_modules {
        if seen_mod.insert(m) {
            unique_modules.push(m);
            let preset = m.preset();
            added_persistent_bytes =
                added_persistent_bytes.saturating_add(preset.disk_overhead_bytes);
            estimated_peak_ram_bytes =
                estimated_peak_ram_bytes.saturating_add(preset.ram_overhead_bytes);
        }
    }

    let projected_persistent_bytes =
        currently_used_disk_bytes.saturating_add(added_persistent_bytes);

    let storage_meter =
        BudgetMeter::compute(projected_persistent_bytes, budget.storage_limit_bytes);
    let staging_meter = BudgetMeter::compute(peak_staging_bytes, budget.staging_limit_bytes);
    let ram_meter = BudgetMeter::compute(estimated_peak_ram_bytes, budget.ram_ceiling_bytes);

    let mut warnings = Vec::new();
    if !storage_meter.within_budget {
        warnings.push(format!(
            "Selected packages require {} MiB persistent storage, exceeding budget of {} MiB.",
            projected_persistent_bytes / (1024 * 1024),
            budget.storage_limit_bytes / (1024 * 1024)
        ));
    }
    if !staging_meter.within_budget {
        warnings.push(format!(
            "Largest package requires {} MiB temporary staging space, exceeding staging limit of {} MiB.",
            peak_staging_bytes / (1024 * 1024),
            budget.staging_limit_bytes / (1024 * 1024)
        ));
    }
    if !ram_meter.within_budget {
        warnings.push(format!(
            "Enabled modules estimate {} MiB peak RAM, exceeding active profile ceiling of {} MiB.",
            estimated_peak_ram_bytes / (1024 * 1024),
            budget.ram_ceiling_bytes / (1024 * 1024)
        ));
    }
    if include_idx && !background_jobs_allowed && !packages_to_install.is_empty() {
        warnings.push(
            "Device is on battery saver / Eco policy: full-text indexing will be deferred until AC power or manual override.".into(),
        );
    }

    let can_proceed =
        storage_meter.within_budget && staging_meter.within_budget && ram_meter.within_budget;

    InstallationPlan {
        packages_to_install,
        already_installed,
        enabled_modules: unique_modules,
        total_download_bytes,
        projected_persistent_bytes,
        peak_staging_bytes,
        estimated_peak_ram_bytes,
        budget_report: BudgetReport {
            storage: storage_meter,
            staging: staging_meter,
            ram: ram_meter,
            background_jobs_allowed,
        },
        can_proceed,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use ark_types::ResourceMode;

    use super::*;
    use crate::manifest::builtin_seed_catalog;

    #[test]
    fn calculates_graphics_style_budget_bars_and_flags_overflow() {
        let catalog = builtin_seed_catalog();
        let tight_budget = ResourceBudget::preset(ResourceMode::Eco, 8_000_000_000);

        // iFixit (~4.26 GB + 160 MB index) fits comfortably inside 8 GB storage & 128 MB Eco RAM
        let ifixit = catalog
            .iter()
            .find(|m| m.package_id.as_str() == "ark:pkg:kiwix.ifixit.en")
            .cloned()
            .expect("seed contains ifixit repair guides");

        let ok_plan = plan_installation_budget(
            &HashSet::new(),
            0,
            std::slice::from_ref(&ifixit),
            &[
                OptionalModuleId::FullTextSearch,
                OptionalModuleId::PersonalVault,
            ],
            true,
            &tight_budget,
            true,
        );
        // Note: Eco staging default is 8 GB / 5 = 1.6 GB, whereas iFixit download is 4.26 GB!
        // That accurately flags temporary staging overflow even when final storage fits!
        assert!(ok_plan.budget_report.storage.within_budget);
        assert!(ok_plan.budget_report.ram.within_budget);
        assert!(!ok_plan.budget_report.staging.within_budget);
        assert!(!ok_plan.can_proceed);

        // With sufficient staging budget, plan succeeds cleanly
        let mut adjusted = tight_budget;
        adjusted.staging_limit_bytes = 5_000_000_000;
        let ready_plan = plan_installation_budget(
            &HashSet::new(),
            0,
            &[ifixit],
            &[
                OptionalModuleId::FullTextSearch,
                OptionalModuleId::PersonalVault,
            ],
            true,
            &adjusted,
            true,
        );
        assert!(ready_plan.can_proceed);
        assert!(ready_plan.warnings.is_empty());
    }
}
