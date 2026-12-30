pub mod installer;
pub mod manifest;
pub mod planner;
pub mod registry;
pub mod updates;

pub use installer::{
    ActivatedPackage, DownloadProgressEvent, InstallStage, PackageInstaller, PendingTransaction,
    build_native_tls_agent, verify_file_sha256,
};
pub use manifest::{CatalogFeed, MirrorEndpoint, OverlayPackageManifest, builtin_seed_catalog};
pub use planner::{
    InstallationPlan, ModuleSelectionPreset, OptionalModuleId, plan_installation_budget,
};
pub use registry::MirrorCatalogStore;
pub use updates::{
    DEFAULT_GITHUB_REPO_SLUG, DEFAULT_REMOTE_MIRRORS_URL, ReleaseInstallerAsset,
    ReleaseUpdateCheckReport, check_github_major_release, fetch_remote_catalog_feed_json,
    is_semver_newer,
};
