mod archive;
mod checksum;
mod community;
mod crypto;
mod download;
mod error;
mod http;
mod locks;
mod package;
mod platform;
mod registry;
mod runtime;
mod self_update;
mod store;
mod tools;

pub use community::CommunitySearchResult;
pub use error::ToolboxError;
pub use locks::{InstanceLock, acquire_instance_lock};
pub use package::{
    Package, PackageArtifact, PackageDependencies, PackageEntrypoint, PackageFormat,
    PackageManifest, PackageRuntime, PackageSource, TrustTier,
};
pub use platform::{format_asset_name, platform_asset, platform_key};
pub use registry::{AssetEntry, Registry, ToolEntry, fetch_registry, sync_registry};
pub use self_update::{
    UpdateStatus, check_for_update, compare_versions, install_update_from_release, parse_version,
};
pub use tools::{
    DoctorCheck, DoctorReport, InstallOutcome, ToolStatus, ToolUpdateCheck, UpdateCheckStatus,
    UpdateFailure, UpdateOutcome, UpdateReport, VerificationResult, VerificationStatus,
    check_update_by_name, check_updates, clean, community_info, doctor, install, install_by_name,
    install_community, installed_versions, list, package_info, remove, run,
    search_community_packages, search_official, sync, update_all, update_by_name, verify_installed,
};
