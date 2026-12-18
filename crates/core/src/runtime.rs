use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::ToolboxError;
use crate::platform::make_directory_private;

const INTERNAL_DIRECTORY: &str = ".zwex";
const VENV_DIRECTORY: &str = "venv";

struct PythonCommand {
    program: PathBuf,
    prefix_args: Vec<OsString>,
}

pub(crate) fn validate_python_requirements_file(
    package_root: &Path,
    requirements: &str,
) -> Result<(), ToolboxError> {
    resolve_package_file(package_root, requirements).map(|_| ())
}

pub(crate) fn ensure_python_available() -> Result<(), ToolboxError> {
    find_python()
        .map(|_| ())
        .ok_or(ToolboxError::PythonUnavailable)
}

pub(crate) fn prepare_python_environment(
    package_root: &Path,
    requirements: Option<&str>,
) -> Result<(), ToolboxError> {
    let python = find_python().ok_or(ToolboxError::PythonUnavailable)?;

    let internal_directory = package_root.join(INTERNAL_DIRECTORY);
    match fs::symlink_metadata(&internal_directory) {
        Ok(_) => {
            return Err(ToolboxError::Archive(
                "the package archive contains the reserved .zwex directory".to_owned(),
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    fs::create_dir(&internal_directory)?;
    make_directory_private(&internal_directory)?;

    let environment_directory = internal_directory.join(VENV_DIRECTORY);
    let mut create = Command::new(&python.program);
    create
        .args(&python.prefix_args)
        .args(["-m", "venv"])
        .arg(&environment_directory)
        .env("PYTHONNOUSERSITE", "1")
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .env_remove("PYTHONUSERBASE")
        .current_dir(package_root);
    let status = create.status().map_err(ToolboxError::Spawn)?;
    if !status.success() {
        return Err(ToolboxError::RuntimeCommandFailed {
            operation: "creating the package Python environment",
            status: status.code(),
        });
    }

    let environment_python = python_environment_executable(package_root)?;
    if let Some(requirements) = requirements {
        let requirements_path = resolve_package_file(package_root, requirements)?;
        let status = Command::new(&environment_python)
            .args([
                "-m",
                "pip",
                "--isolated",
                "--require-virtualenv",
                "install",
                "--disable-pip-version-check",
                "--no-input",
                "--requirement",
            ])
            .arg(requirements_path)
            .env("PYTHONNOUSERSITE", "1")
            .env_remove("PYTHONHOME")
            .env_remove("PYTHONPATH")
            .env_remove("PYTHONUSERBASE")
            .current_dir(package_root)
            .status()
            .map_err(ToolboxError::Spawn)?;
        if !status.success() {
            return Err(ToolboxError::RuntimeCommandFailed {
                operation: "installing Python requirements",
                status: status.code(),
            });
        }
    }

    Ok(())
}

pub(crate) fn python_environment_executable(package_root: &Path) -> Result<PathBuf, ToolboxError> {
    let internal_directory = package_root.join(INTERNAL_DIRECTORY);
    let environment_directory = internal_directory.join(VENV_DIRECTORY);
    for directory in [&internal_directory, &environment_directory] {
        let metadata =
            fs::symlink_metadata(directory).map_err(|_| ToolboxError::PythonEnvironmentInvalid)?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(ToolboxError::PythonEnvironmentInvalid);
        }
    }

    #[cfg(windows)]
    let executable_directory = environment_directory.join("Scripts");
    #[cfg(not(windows))]
    let executable_directory = environment_directory.join("bin");
    let parent_metadata = fs::symlink_metadata(&executable_directory)
        .map_err(|_| ToolboxError::PythonEnvironmentInvalid)?;
    if parent_metadata.file_type().is_symlink() || !parent_metadata.is_dir() {
        return Err(ToolboxError::PythonEnvironmentInvalid);
    }

    #[cfg(windows)]
    let executable = executable_directory.join("python.exe");
    #[cfg(not(windows))]
    let executable = executable_directory.join("python");

    let metadata = fs::metadata(&executable).map_err(|_| ToolboxError::PythonEnvironmentInvalid)?;
    if !metadata.is_file() {
        return Err(ToolboxError::PythonEnvironmentInvalid);
    }

    Ok(executable)
}

pub(crate) fn python_environment_exists(package_root: &Path) -> bool {
    python_environment_executable(package_root).is_ok()
}

pub(crate) fn configure_python_command(
    command: &mut Command,
    package_root: &Path,
    python_executable: &Path,
) -> Result<(), ToolboxError> {
    let scripts_directory = python_executable
        .parent()
        .ok_or(ToolboxError::PythonEnvironmentInvalid)?;
    let mut paths = vec![scripts_directory.to_path_buf()];
    if let Some(path) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&path));
    }
    let path = std::env::join_paths(paths)
        .map_err(|error| ToolboxError::RuntimeConfiguration(error.to_string()))?;

    command
        .env("PATH", path)
        .env(
            "VIRTUAL_ENV",
            package_root.join(INTERNAL_DIRECTORY).join(VENV_DIRECTORY),
        )
        .env("PYTHONNOUSERSITE", "1")
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .env_remove("PYTHONUSERBASE");
    Ok(())
}

fn find_python() -> Option<PythonCommand> {
    #[cfg(windows)]
    let candidates = ["python.exe", "python3.exe", "py.exe"];
    #[cfg(not(windows))]
    let candidates = ["python3", "python"];

    candidates.into_iter().find_map(|candidate| {
        let program = find_on_path(candidate)?;
        let prefix_args = if cfg!(windows) && candidate == "py.exe" {
            vec![OsString::from("-3")]
        } else {
            Vec::new()
        };
        let command = PythonCommand {
            program,
            prefix_args,
        };
        supports_python3_venv(&command).then_some(command)
    })
}

fn supports_python3_venv(command: &PythonCommand) -> bool {
    Command::new(&command.program)
        .args(&command.prefix_args)
        .args([
            "-c",
            "import sys, venv; raise SystemExit(0 if sys.version_info.major == 3 else 1)",
        ])
        .env("PYTHONNOUSERSITE", "1")
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .env_remove("PYTHONUSERBASE")
        .output()
        .is_ok_and(|output| output.status.success())
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(name);
        if fs::metadata(&candidate).is_ok_and(|metadata| metadata.is_file()) {
            return Some(candidate);
        }
    }
    None
}

fn resolve_package_file(root: &Path, relative: &str) -> Result<PathBuf, ToolboxError> {
    let mut current = root.to_path_buf();
    let components: Vec<_> = relative.split('/').collect();
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let metadata = fs::symlink_metadata(&current).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ToolboxError::InvalidManifest(format!(
                    "declared requirements file {relative:?} does not exist"
                ))
            } else {
                ToolboxError::Io(error)
            }
        })?;
        if metadata.file_type().is_symlink()
            || (index + 1 == components.len() && !metadata.is_file())
            || (index + 1 < components.len() && !metadata.is_dir())
        {
            return Err(ToolboxError::InvalidManifest(format!(
                "requirements file {relative:?} is not a regular file inside the package"
            )));
        }
    }
    Ok(current)
}
