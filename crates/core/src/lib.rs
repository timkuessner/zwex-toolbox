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

pub use error::ToolboxError;
pub use locks::{InstanceLock, acquire_instance_lock};
pub use package::{
    Package, PackageArtifact, PackageDependencies, PackageEntrypoint, PackageFormat, PackageHook,
    PackageHooks, PackageManifest, PackageRuntime, PackageSource, TrustTier, validate_repository,
};
pub use platform::{format_asset_name, platform_asset, platform_key};
pub use registry::{Registry, RegistryEntry, fetch_registry};
pub use self_update::{
    UpdateStatus, check_for_update, compare_versions, install_update_from_release, parse_version,
};
pub use tools::{
    COMMUNITY_LIST_LIMIT, InstallOutcome, InstallPlan, InstalledTool, ToolInfo, ToolListing,
    ToolUpdateCheck, ToolUpdateStatus, check_updates, install_package, installed_tool,
    installed_tools, list_available, list_installed, plan_install, remove, resolve_package, run,
    run_until, search_tools,
};
