pub mod installer;
pub mod manifest;
pub mod planner;
pub mod registry;

pub use installer::{
    ActivatedPackage, DownloadProgressEvent, InstallStage, PackageInstaller, PendingTransaction,
    build_native_tls_agent, verify_file_sha256,
};
pub use manifest::{CatalogFeed, MirrorEndpoint, OverlayPackageManifest, builtin_seed_catalog};
pub use planner::{
    InstallationPlan, ModuleSelectionPreset, OptionalModuleId, plan_installation_budget,
};
pub use registry::MirrorCatalogStore;
