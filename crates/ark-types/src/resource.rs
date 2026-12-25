use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceMode {
    Eco,
    Balanced,
    Performance,
    Custom,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevicePowerState {
    pub on_battery: bool,
    pub battery_percent: Option<u8>,
    pub low_power_saver: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceBudget {
    pub mode: ResourceMode,
    pub storage_limit_bytes: u64,
    pub staging_limit_bytes: u64,
    pub ram_ceiling_bytes: u64,
    pub max_background_threads: u8,
    pub allow_background_on_battery: bool,
}

impl ResourceBudget {
    pub fn preset(mode: ResourceMode, available_storage_bytes: u64) -> Self {
        let staging_limit_bytes = (available_storage_bytes / 5).max(64 * 1024 * 1024);
        match mode {
            ResourceMode::Eco => Self {
                mode,
                storage_limit_bytes: available_storage_bytes,
                staging_limit_bytes,
                ram_ceiling_bytes: 128 * 1024 * 1024,
                max_background_threads: 1,
                allow_background_on_battery: false,
            },
            ResourceMode::Balanced | ResourceMode::Custom => Self {
                mode,
                storage_limit_bytes: available_storage_bytes,
                staging_limit_bytes,
                ram_ceiling_bytes: 384 * 1024 * 1024,
                max_background_threads: 2,
                allow_background_on_battery: false,
            },
            ResourceMode::Performance => Self {
                mode,
                storage_limit_bytes: available_storage_bytes,
                staging_limit_bytes,
                ram_ceiling_bytes: 1024 * 1024 * 1024,
                max_background_threads: 4,
                allow_background_on_battery: true,
            },
        }
    }
}

/// Visual meter used by the UI ("game graphics settings bar") to show budget consumption.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetMeter {
    pub used_bytes: u64,
    pub limit_bytes: u64,
    pub utilization_permille: u16,
    pub within_budget: bool,
}

impl BudgetMeter {
    pub fn compute(used_bytes: u64, limit_bytes: u64) -> Self {
        let utilization_permille = if limit_bytes == 0 {
            if used_bytes == 0 { 0 } else { 1000 }
        } else {
            let scaled = (u128::from(used_bytes) * 1000) / u128::from(limit_bytes);
            u16::try_from(scaled.min(9999)).unwrap_or(9999)
        };
        Self {
            used_bytes,
            limit_bytes,
            utilization_permille,
            within_budget: used_bytes <= limit_bytes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetReport {
    pub storage: BudgetMeter,
    pub staging: BudgetMeter,
    pub ram: BudgetMeter,
    pub background_jobs_allowed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_budget_meter_accurately() {
        let meter = BudgetMeter::compute(250, 1000);
        assert_eq!(meter.utilization_permille, 250);
        assert!(meter.within_budget);

        let over = BudgetMeter::compute(1200, 1000);
        assert_eq!(over.utilization_permille, 1200);
        assert!(!over.within_budget);
    }
}
