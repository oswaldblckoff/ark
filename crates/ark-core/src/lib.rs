use std::collections::BTreeMap;

use ark_types::{
    ArkError, BudgetMeter, BudgetReport, DevicePowerState, PackageId, ResourceBudget, ResourceMode,
};
use serde::{Deserialize, Serialize};

/// Primary ARK user workspace modes unifying offline libraries and everyday workflows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceMode {
    Library,
    Atlas,
    VaultLearn,
    Toolbox,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledPackageRecord {
    pub id: PackageId,
    pub display_name: String,
    pub version: String,
    pub format: String,
    pub archive_bytes: u64,
    pub index_bytes: u64,
    pub license_spdx: String,
}

impl InstalledPackageRecord {
    pub fn total_disk_bytes(&self) -> u64 {
        self.archive_bytes.saturating_add(self.index_bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineSnapshot {
    pub engine_version: String,
    pub active_mode: WorkspaceMode,
    pub resource_mode: ResourceMode,
    pub installed_package_count: usize,
    pub micro_format_version: u16,
    pub budget_report: BudgetReport,
}

/// Core UI-agnostic ARK coordinator managing modes, package inventory, and resource budgets.
#[derive(Debug)]
pub struct ArkEngine {
    active_mode: WorkspaceMode,
    budget: ResourceBudget,
    power_state: DevicePowerState,
    packages: BTreeMap<PackageId, InstalledPackageRecord>,
}

impl ArkEngine {
    pub fn new(budget: ResourceBudget) -> Self {
        Self {
            active_mode: WorkspaceMode::Library,
            budget,
            power_state: DevicePowerState::default(),
            packages: BTreeMap::new(),
        }
    }

    pub fn active_mode(&self) -> WorkspaceMode {
        self.active_mode
    }

    pub fn set_active_mode(&mut self, mode: WorkspaceMode) {
        self.active_mode = mode;
    }

    pub fn set_power_state(&mut self, state: DevicePowerState) {
        self.power_state = state;
    }

    pub fn set_resource_budget(&mut self, budget: ResourceBudget) {
        self.budget = budget;
    }

    pub fn register_package(&mut self, record: InstalledPackageRecord) -> Result<(), ArkError> {
        if self.packages.contains_key(&record.id) {
            return Err(ArkError::PackageAlreadyRegistered(record.id.to_string()));
        }
        let projected_storage = self
            .total_installed_bytes()
            .saturating_add(record.total_disk_bytes());
        if projected_storage > self.budget.storage_limit_bytes {
            return Err(ArkError::BudgetExceeded {
                dimension: "storage",
                required: projected_storage,
                limit: self.budget.storage_limit_bytes,
            });
        }
        self.packages.insert(record.id.clone(), record);
        Ok(())
    }

    pub fn remove_package(&mut self, id: &PackageId) -> Result<InstalledPackageRecord, ArkError> {
        self.packages
            .remove(id)
            .ok_or_else(|| ArkError::PackageNotFound(id.to_string()))
    }

    pub fn list_packages(&self) -> Vec<&InstalledPackageRecord> {
        self.packages.values().collect()
    }

    pub fn total_installed_bytes(&self) -> u64 {
        self.packages
            .values()
            .fold(0u64, |acc, pkg| acc.saturating_add(pkg.total_disk_bytes()))
    }

    pub fn background_jobs_allowed(&self) -> bool {
        if self.power_state.low_power_saver {
            return false;
        }
        if let Some(pct) = self.power_state.battery_percent
            && self.power_state.on_battery
            && pct <= 20
        {
            return false;
        }
        if self.power_state.on_battery && !self.budget.allow_background_on_battery {
            return false;
        }
        true
    }

    pub fn evaluate_budget(
        &self,
        planned_additional_storage: u64,
        planned_staging_bytes: u64,
        estimated_ram_bytes: u64,
    ) -> BudgetReport {
        let total_storage = self
            .total_installed_bytes()
            .saturating_add(planned_additional_storage);
        BudgetReport {
            storage: BudgetMeter::compute(total_storage, self.budget.storage_limit_bytes),
            staging: BudgetMeter::compute(planned_staging_bytes, self.budget.staging_limit_bytes),
            ram: BudgetMeter::compute(estimated_ram_bytes, self.budget.ram_ceiling_bytes),
            background_jobs_allowed: self.background_jobs_allowed(),
        }
    }

    pub fn snapshot(&self) -> EngineSnapshot {
        // Baseline idle core footprint estimate before heavy optional modules are loaded.
        let baseline_ram_bytes = 32 * 1024 * 1024;
        EngineSnapshot {
            engine_version: env!("CARGO_PKG_VERSION").to_owned(),
            active_mode: self.active_mode,
            resource_mode: self.budget.mode,
            installed_package_count: self.packages.len(),
            micro_format_version: ark_micro::MICRO_FORMAT_VERSION,
            budget_report: self.evaluate_budget(0, 0, baseline_ram_bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_storage_budget_and_battery_governor() {
        let budget = ResourceBudget::preset(ResourceMode::Balanced, 500 * 1024 * 1024);
        let mut engine = ArkEngine::new(budget);

        let pkg = InstalledPackageRecord {
            id: PackageId::parse("kiwix.ifixit.en").expect("valid id"),
            display_name: "iFixit Repair Guides".into(),
            version: "2026.04".into(),
            format: "zim".into(),
            archive_bytes: 200 * 1024 * 1024,
            index_bytes: 25 * 1024 * 1024,
            license_spdx: "CC-BY-NC-SA-3.0".into(),
        };
        engine.register_package(pkg).expect("fits within 500 MiB");
        assert_eq!(engine.list_packages().len(), 1);

        let oversized = InstalledPackageRecord {
            id: PackageId::parse("kiwix.wikipedia.full").expect("valid id"),
            display_name: "Wikipedia Full".into(),
            version: "2026.04".into(),
            format: "zim".into(),
            archive_bytes: 400 * 1024 * 1024,
            index_bytes: 50 * 1024 * 1024,
            license_spdx: "CC-BY-SA-4.0".into(),
        };
        assert!(matches!(
            engine.register_package(oversized),
            Err(ArkError::BudgetExceeded { .. })
        ));

        assert!(engine.background_jobs_allowed());
        engine.set_power_state(DevicePowerState {
            on_battery: true,
            battery_percent: Some(75),
            low_power_saver: false,
        });
        assert!(!engine.background_jobs_allowed());
    }
}
