use std::fs;
use std::path::{Path, PathBuf};

use ark_types::{DevicePowerState, ResourceMode};
use serde::{Deserialize, Serialize};

use crate::hardware::HardwareTelemetry;

/// Device form-factor driving responsive layout defaults and mobile energy governance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormFactor {
    Desktop,
    Phone,
    Tablet,
    Embedded,
}

impl FormFactor {
    pub fn detect_compile_target() -> Self {
        if cfg!(any(target_os = "android", target_os = "ios")) {
            Self::Phone
        } else {
            Self::Desktop
        }
    }

    pub fn is_mobile(self) -> bool {
        matches!(self, Self::Phone | Self::Tablet)
    }
}

/// Application foreground/background lifecycle state reported by mobile and desktop OS shells.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppLifecycleState {
    #[default]
    Foreground,
    Background,
    Suspended,
}

/// OS thermal headroom signal used to throttle CPU-heavy indexing and animations on phones.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThermalState {
    #[default]
    Nominal,
    Fair,
    Serious,
    Critical,
}

/// Three-tier UI motion & Lottie policy tied directly to `Eco / Balanced / Performance` modes
/// and live battery/thermal telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionTier {
    /// Zero Lottie instances; pure static SVG icons (`Eco`, Battery Saver, Reduced Motion, or High Thermal).
    Off,
    /// Lazy-on-interaction Lottie animations on primary navigation (`nav-*`) and hero actions (`Balanced`).
    Essential,
    /// Full tactile lazy-on-interaction Lottie animations across all interactive controls (`Performance`).
    FullTactile,
}

/// Live mobile & cross-device runtime policy state governed by `ArkEngine`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileRuntimeState {
    pub form_factor: FormFactor,
    pub lifecycle: AppLifecycleState,
    pub thermal: ThermalState,
    pub prefers_reduced_motion: bool,
    pub external_storage_root: Option<PathBuf>,
}

impl Default for MobileRuntimeState {
    fn default() -> Self {
        Self {
            form_factor: FormFactor::detect_compile_target(),
            lifecycle: AppLifecycleState::Foreground,
            thermal: ThermalState::Nominal,
            prefers_reduced_motion: false,
            external_storage_root: None,
        }
    }
}

impl MobileRuntimeState {
    /// Computes the active UI motion tier from `ResourceMode`, OS accessibility, power, and thermals.
    pub fn compute_motion_tier(&self, mode: ResourceMode, power: &DevicePowerState) -> MotionTier {
        if self.prefers_reduced_motion
            || self.lifecycle != AppLifecycleState::Foreground
            || self.thermal >= ThermalState::Serious
            || power.low_power_saver
        {
            return MotionTier::Off;
        }
        if power.on_battery && power.battery_percent.is_some_and(|pct| pct <= 20) {
            return MotionTier::Off;
        }

        match mode {
            ResourceMode::Eco => MotionTier::Off,
            ResourceMode::Balanced | ResourceMode::Custom => MotionTier::Essential,
            ResourceMode::Performance => {
                if self.thermal >= ThermalState::Fair && self.form_factor.is_mobile() {
                    MotionTier::Essential
                } else {
                    MotionTier::FullTactile
                }
            }
        }
    }

    /// Determines whether background indexing and graph auto-discovery may execute right now.
    pub fn allows_background_work(&self, power_and_budget_allows: bool) -> bool {
        if !power_and_budget_allows {
            return false;
        }
        if self.thermal >= ThermalState::Serious {
            return false;
        }
        if self.lifecycle == AppLifecycleState::Suspended {
            return false;
        }
        // On mobile phones/tablets, immediately suspend heavy CPU indexing when backgrounded
        if self.form_factor.is_mobile() && self.lifecycle == AppLifecycleState::Background {
            return false;
        }
        true
    }

    /// Recommends an adaptive document batch size for incremental Tantivy indexing so phones stay cool.
    pub fn recommended_index_batch_size(
        &self,
        requested: usize,
        mode: ResourceMode,
        power: &DevicePowerState,
    ) -> usize {
        let cap = if self.thermal >= ThermalState::Serious {
            8
        } else if self.form_factor.is_mobile() || power.on_battery || mode == ResourceMode::Eco {
            32
        } else if mode == ResourceMode::Balanced {
            128
        } else {
            512
        };
        requested.clamp(1, cap)
    }
}

/// Diagnostic probe of an internal or removable (SD card / USB OTG) storage directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageRootProbe {
    pub path: String,
    pub exists: bool,
    pub writable: bool,
    pub free_disk_bytes: u64,
    pub total_disk_bytes: u64,
}

pub fn probe_storage_directory(path: &Path) -> StorageRootProbe {
    let exists = path.exists() && path.is_dir();
    let writable = if exists {
        let probe_file = path.join(".ark_write_probe.tmp");
        match fs::write(&probe_file, b"ok") {
            Ok(()) => {
                let _ = fs::remove_file(&probe_file);
                true
            }
            Err(_) => false,
        }
    } else {
        false
    };
    let hw = HardwareTelemetry::detect(if exists { Some(path) } else { None });
    StorageRootProbe {
        path: path.display().to_string(),
        exists,
        writable,
        free_disk_bytes: hw.free_disk_bytes,
        total_disk_bytes: hw.total_disk_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_tier_adapts_to_resource_mode_battery_and_thermals() {
        let mut state = MobileRuntimeState {
            form_factor: FormFactor::Phone,
            ..MobileRuntimeState::default()
        };
        let plugged = DevicePowerState::default();

        assert_eq!(
            state.compute_motion_tier(ResourceMode::Eco, &plugged),
            MotionTier::Off
        );
        assert_eq!(
            state.compute_motion_tier(ResourceMode::Balanced, &plugged),
            MotionTier::Essential
        );
        assert_eq!(
            state.compute_motion_tier(ResourceMode::Performance, &plugged),
            MotionTier::FullTactile
        );

        // Low battery (<= 20%) forces MotionTier::Off even in Performance mode
        let low_bat = DevicePowerState {
            on_battery: true,
            battery_percent: Some(15),
            low_power_saver: false,
        };
        assert_eq!(
            state.compute_motion_tier(ResourceMode::Performance, &low_bat),
            MotionTier::Off
        );

        // High device temperature forces MotionTier::Off and suspends background work
        state.thermal = ThermalState::Serious;
        assert_eq!(
            state.compute_motion_tier(ResourceMode::Performance, &plugged),
            MotionTier::Off
        );
        assert!(!state.allows_background_work(true));
    }
}
