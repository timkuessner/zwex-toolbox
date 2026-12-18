use std::process::ExitCode;

use toolbox_core::{
    Package, PackageRuntime, community_info, package_info as official_package_info,
};

use super::{REGISTRY_URL, finish, is_community_reference};

pub fn package_info(reference: &str) -> ExitCode {
    let result = if is_community_reference(reference) {
        community_info(reference)
    } else {
        official_package_info(REGISTRY_URL, reference)
    };
    finish(result, |package| {
        print_package(&package);
        ExitCode::SUCCESS
    })
}

fn print_package(package: &Package) {
    println!("Name:        {}", package.name);
    println!("Version:     {}", package.version);
    println!("Description: {}", package.description);
    println!("License:     {}", package.license.as_deref().unwrap_or("-"));
    println!("Runtime:     {}", package.entrypoint.runtime);
    println!("Entrypoint:  {}", package.entrypoint.path);
    if package.entrypoint.runtime == PackageRuntime::Python {
        if let Some(requirements) = package
            .dependencies
            .as_ref()
            .and_then(|d| d.requirements.as_deref())
        {
            println!("Requirements: {requirements}");
        }
        println!("Environment: package-local Python virtual environment");
    }
    println!(
        "Source:      {} ({})",
        package.source.repository(),
        package.source.trust()
    );
    println!("Artifacts:");
    for (platform, artifact) in &package.artifacts {
        println!("  {platform}: {} ({})", artifact.file, artifact.format);
    }
}
