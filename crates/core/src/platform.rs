use std::path::Path;

pub fn platform_key() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

pub fn format_asset_name(os: &str, arch: &str, is_windows: bool) -> String {
    let extension = if is_windows { ".exe" } else { "" };
    format!("zwex-toolbox-{os}-{arch}{extension}")
}

pub fn platform_asset() -> String {
    format_asset_name(std::env::consts::OS, std::env::consts::ARCH, cfg!(windows))
}

pub(crate) fn make_executable(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(path)?.permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(path, permissions)
    }

    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

pub(crate) fn make_directory_private(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }

    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}
