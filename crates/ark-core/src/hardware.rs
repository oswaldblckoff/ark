use std::path::Path;

use serde::{Deserialize, Serialize};
use sysinfo::{Disks, MemoryRefreshKind, RefreshKind, System};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareTelemetry {
    pub total_ram_bytes: u64,
    pub available_ram_bytes: u64,
    pub total_disk_bytes: u64,
    pub free_disk_bytes: u64,
    pub logical_cpu_cores: usize,
}

impl HardwareTelemetry {
    /// Probes host RAM, CPU count, and free disk space on the volume backing `target_path`
    /// without scanning processes or network interfaces.
    pub fn detect(target_path: Option<&Path>) -> Self {
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing().with_memory(MemoryRefreshKind::everything()),
        );
        sys.refresh_memory();

        let total_ram_bytes = sys.total_memory();
        let available_ram_bytes = sys.available_memory();
        let logical_cpu_cores = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1);

        let disks = Disks::new_with_refreshed_list();
        let probe_dir = target_path
            .map(Path::to_path_buf)
            .or_else(|| std::env::current_dir().ok());

        let mut best_match_len = 0usize;
        let mut selected_disk: Option<(u64, u64)> = None;

        for disk in &disks {
            let mount = disk.mount_point();
            if let Some(ref dir) = probe_dir
                && dir.starts_with(mount)
            {
                let len = mount.as_os_str().len();
                if len >= best_match_len {
                    best_match_len = len;
                    selected_disk = Some((disk.total_space(), disk.available_space()));
                }
            } else if selected_disk.is_none() {
                selected_disk = Some((disk.total_space(), disk.available_space()));
            }
        }

        let (total_disk_bytes, free_disk_bytes) = selected_disk.unwrap_or((0, 0));

        Self {
            total_ram_bytes,
            available_ram_bytes,
            total_disk_bytes,
            free_disk_bytes,
            logical_cpu_cores,
        }
    }
}
