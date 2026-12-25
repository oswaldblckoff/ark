pub mod installer;
pub mod manifest;
pub mod planner;
pub mod registry;

pub use installer::{
    ActivatedPackage, InstallStage, PackageInstaller, PendingTransaction, verify_file_sha256,
};
pub use manifest::{CatalogFeed, MirrorEndpoint, OverlayPackageManifest, builtin_seed_catalog};
pub use planner::{
    InstallationPlan, ModuleSelectionPreset, OptionalModuleId, plan_installation_budget,
};
pub use registry::MirrorCatalogStore;
