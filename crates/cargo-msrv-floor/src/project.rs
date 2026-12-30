//! Reads the targets, editions and dependencies of a project through Cargo.

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use cargo_metadata::{Edition, MetadataCommand, Package, Target, TargetKind};

use crate::{Finding, Location, Version};

pub struct Project {
    /// The workspace root.
    pub root: PathBuf,
    /// Root source files of the libraries, binaries and build scripts.
    pub targets: Vec<PathBuf>,
    /// Requirements of the editions and dependencies.
    pub findings: Vec<Finding>,
    pub warnings: Vec<String>,
}

/// Loads the package of `manifest_path`, or every member if it is a virtual
/// workspace. Without a path, the manifest is searched like Cargo does.
///
/// Problems with dependencies only produce a warning.
pub fn load(manifest_path: Option<&Path>) -> anyhow::Result<Project> {
    let manifest = match manifest_path {
        Some(path) => path.to_path_buf(),
        None => find_manifest()?,
    };
    let metadata = MetadataCommand::new()
        .manifest_path(&manifest)
        .no_deps()
        .exec()?;

    let canonical = fs::canonicalize(&manifest)?;
    let members = metadata.workspace_packages();
    let own = members
        .iter()
        .find(|p| fs::canonicalize(&p.manifest_path).is_ok_and(|path| path == canonical))
        .copied();
    let packages = match own {
        Some(package) => vec![package],
        None => members,
    };

    let mut project = Project {
        root: metadata.workspace_root.clone().into(),
        targets: packages
            .iter()
            .flat_map(|package| &package.targets)
            .filter(|target| is_built(target))
            .map(|target| target.src_path.clone().into())
            .collect(),
        findings: packages.iter().filter_map(|p| edition_floor(p)).collect(),
        warnings: Vec::new(),
    };

    let lock = project.root.join("Cargo.lock");
    if !lock.is_file() {
        project
            .warnings
            .push("skipped dependencies: Cargo.lock not found".to_string());
        return Ok(project);
    }
    match dependency_floors(&manifest, own.is_none(), &lock) {
        Ok(findings) => project.findings.extend(findings),
        Err(error) => project
            .warnings
            .push(format!("skipped dependencies: {error:#}")),
    }
    Ok(project)
}

fn find_manifest() -> anyhow::Result<PathBuf> {
    let dir = env::current_dir()?;
    dir.ancestors()
        .map(|dir| dir.join("Cargo.toml"))
        .find(|path| path.is_file())
        .with_context(|| format!("no Cargo.toml in {} or its parents", dir.display()))
}

/// Returns whether a plain `cargo build` compiles this target.
fn is_built(target: &Target) -> bool {
    let is_test = target.kind.iter().any(|kind| {
        matches!(
            kind,
            TargetKind::Bench | TargetKind::Example | TargetKind::Test | TargetKind::Unknown(_)
        )
    });
    !is_test && target.required_features.is_empty()
}

fn edition_floor(package: &Package) -> Option<Finding> {
    let minor = match package.edition {
        Edition::E2018 => 31,
        Edition::E2021 => 56,
        Edition::E2024 => 85,
        _ => return None,
    };
    Some(Finding {
        version: Version::new(1, minor, 0),
        label: format!("edition {}", package.edition),
        location: Location {
            file: package.manifest_path.clone().into(),
            line: None,
        },
    })
}

/// Returns the `rust-version` of every dependency that a normal build uses.
///
/// Workspace members are left out: their `rust-version` is what the user
/// claims, not evidence. The location is `lock`, which selects the versions.
fn dependency_floors(
    manifest: &Path,
    whole_workspace: bool,
    lock: &Path,
) -> anyhow::Result<Vec<Finding>> {
    let host = host()?;
    let metadata = MetadataCommand::new()
        .manifest_path(manifest)
        .other_options(["--locked", "--filter-platform", &host].map(String::from))
        .exec()?;
    let used = used_packages(manifest, whole_workspace, &host)?;

    let mut findings = Vec::new();
    for (name, version) in used {
        let mut matches = metadata
            .packages
            .iter()
            .filter(|p| *p.name == name && p.version == version);
        // The same version can come from two sources. Then it is unclear which
        // one is used.
        let (Some(package), None) = (matches.next(), matches.next()) else {
            continue;
        };
        if metadata.workspace_members.contains(&package.id) {
            continue;
        }
        if let Some(rust_version) = &package.rust_version {
            findings.push(Finding {
                version: rust_version.clone(),
                label: format!("dependency {name} {version}"),
                location: Location {
                    file: lock.to_path_buf(),
                    line: None,
                },
            });
        }
    }
    Ok(findings)
}

/// Lists the packages in a normal build for `host` with default features.
///
/// The graph in `cargo metadata` is not enough. It also contains dependencies
/// that only dev-dependencies or other workspace members enable.
fn used_packages(
    manifest: &Path,
    whole_workspace: bool,
    host: &str,
) -> anyhow::Result<BTreeSet<(String, Version)>> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .args(["tree", "--locked", "--edges", "normal,build"])
        .args(["--prefix", "none", "--format", "{p}", "--target", host])
        .arg("--manifest-path")
        .arg(manifest);
    if whole_workspace {
        command.arg("--workspace");
    }
    // Lines look like `name v1.2.3 (source) (*)`.
    let packages = output(command)?
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.next()?;
            let version = words.next()?.strip_prefix('v')?;
            Some((name.to_string(), Version::parse(version).ok()?))
        })
        .collect();
    Ok(packages)
}

fn host() -> anyhow::Result<String> {
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
    let mut command = Command::new(rustc);
    command.arg("-vV");
    output(command)?
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(String::from)
        .context("rustc did not report its host")
}

fn output(mut command: Command) -> anyhow::Result<String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command
        .output()
        .with_context(|| format!("could not run {program}"))?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8(output.stdout)?)
}
