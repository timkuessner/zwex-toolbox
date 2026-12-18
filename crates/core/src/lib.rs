mod checksum;
mod crypto;
mod download;
mod error;
mod http;
mod locks;
mod platform;
mod registry;
mod self_update;
mod store;
mod tools;

pub use error::ToolboxError;
pub use locks::{InstanceLock, acquire_instance_lock};
pub use platform::{format_asset_name, platform_asset, platform_key};
pub use registry::{AssetEntry, Registry, ToolEntry, fetch_registry};
pub use self_update::{
    UpdateStatus, check_for_update, compare_versions, install_update_from_release, parse_version,
};
pub use tools::{
    InstallOutcome, ToolStatus, ToolUpdateCheck, UpdateCheckStatus, UpdateFailure, UpdateOutcome,
    UpdateReport, check_update_by_name, check_updates, install, install_by_name, list, remove, run,
    update_all, update_by_name,
};
