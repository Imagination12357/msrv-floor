//! Reads the targets, editions and dependencies of a project through Cargo.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use cargo_metadata::{Dependency, DependencyKind, Edition, Metadata, MetadataCommand};
use cargo_metadata::{Package, Target, TargetKind};
use semver::Version;

use crate::analysis::{Finding, Location};
use crate::relax::{Workspace, relax};
use crate::rules::STD_CRATES;
use crate::walk::SourcePackage;

pub struct Project {
    /// The workspace root.
    pub root: PathBuf,
    /// The sources of the analysed packages.
    pub packages: Vec<SourcePackage>,
    /// Requirements of the editions and dependencies.
    pub findings: Vec<Finding>,
    pub warnings: Vec<String>,
    /// The workspace without dependencies.
    metadata: Metadata,
    /// The manifest of the analysed package, or `None` for every member.
    package: Option<PathBuf>,
}

/// A package of the project and the Rust version that it claims to support.
#[derive(Debug)]
pub struct Member {
    pub name: String,
    pub manifest: PathBuf,
    pub rust_version: Option<Version>,
}

/// Lists the package of `manifest_path`, or every member if it is a virtual
/// workspace. Without a path, the manifest is searched like Cargo does.
pub fn members(manifest_path: Option<&Path>) -> anyhow::Result<Vec<Member>> {
    let (metadata, own) = read_workspace(manifest_path)?;
    let packages = selected_packages(&metadata, own.as_deref());
    Ok(packages
        .iter()
        .map(|package| Member {
            name: package.name.to_string(),
            manifest: package.manifest_path.clone().into(),
            rust_version: package.rust_version.clone(),
        })
        .collect())
}

/// Loads the same packages as [`members`].
pub fn load(manifest_path: Option<&Path>) -> anyhow::Result<Project> {
    let (metadata, package) = read_workspace(manifest_path)?;
    let packages = selected_packages(&metadata, package.as_deref());

    Ok(Project {
        root: metadata.workspace_root.clone().into(),
        packages: packages.iter().map(|p| source_package(p)).collect(),
        findings: packages.iter().filter_map(|p| edition_floor(p)).collect(),
        warnings: Vec::new(),
        package,
        metadata,
    })
}

/// Reads the workspace without dependencies, and returns the manifest of the
/// package of `manifest_path` unless it is a virtual workspace.
fn read_workspace(manifest_path: Option<&Path>) -> anyhow::Result<(Metadata, Option<PathBuf>)> {
    let manifest = match manifest_path {
        Some(path) => path.to_path_buf(),
        None => find_manifest()?,
    };
    let metadata = MetadataCommand::new()
        .manifest_path(&manifest)
        .no_deps()
        .exec()?;

    let canonical = fs::canonicalize(&manifest)?;
    let own = metadata
        .workspace_packages()
        .iter()
        .find(|p| fs::canonicalize(&p.manifest_path).is_ok_and(|path| path == canonical))
        .map(|package| package.manifest_path.clone().into());
    Ok((metadata, own))
}

/// Returns the package with the manifest `own`, or every member without one.
fn selected_packages<'a>(metadata: &'a Metadata, own: Option<&Path>) -> Vec<&'a Package> {
    let mut packages = metadata.workspace_packages();
    packages.retain(|package| own.is_none_or(|own| own == package.manifest_path.as_std_path()));
    packages
}

impl Project {
    /// Adds the requirements of the dependencies. Problems only produce a warning.
    ///
    /// The versions come from the lock file. With `relax`, older ones that the
    /// manifests allow are tried if the locked ones need more than `floor`, the
    /// highest requirement so far.
    pub fn add_dependencies(&mut self, floor: Option<&Version>, relax: bool) {
        if !self.has_dependencies() {
            return;
        }
        let findings = match self.locked_dependencies() {
            Ok(locked) if relax && highest(&locked) > floor => {
                match self.relaxed_dependencies(floor, highest(&locked)) {
                    Ok(relaxed) if highest(&relaxed) <= highest(&locked) => relaxed,
                    Ok(_) => locked,
                    Err(error) => {
                        self.warnings.push(format!(
                            "used the dependency versions in Cargo.lock, older ones may be possible: {error:#}"
                        ));
                        locked
                    }
                }
            }
            Ok(locked) => locked,
            Err(locked) if relax => match self.relaxed_dependencies(floor, None) {
                Ok(relaxed) => relaxed,
                Err(error) => {
                    self.warnings
                        .push(format!("skipped dependencies: {locked:#}; {error:#}"));
                    return;
                }
            },
            Err(error) => {
                self.warnings
                    .push(format!("skipped dependencies, try --relax-deps: {error:#}"));
                return;
            }
        };
        self.findings.extend(findings);
    }

    fn has_dependencies(&self) -> bool {
        selected_packages(&self.metadata, self.package.as_deref())
            .iter()
            .flat_map(|p| &p.dependencies)
            .any(|dependency| dependency.kind != DependencyKind::Development)
    }

    /// The manifest that stands for the whole analysis.
    fn manifest(&self) -> PathBuf {
        let root = || self.root.join("Cargo.toml");
        self.package.clone().unwrap_or_else(root)
    }

    fn locked_dependencies(&self) -> anyhow::Result<Vec<Finding>> {
        let lock = self.root.join("Cargo.lock");
        if !lock.is_file() {
            bail!("Cargo.lock not found");
        }
        dependency_floors(&self.manifest(), &host()?, &lock)
    }

    fn relaxed_dependencies(
        &self,
        floor: Option<&Version>,
        limit: Option<&Version>,
    ) -> anyhow::Result<Vec<Finding>> {
        let host = host()?;
        let workspace = Workspace::copy(&self.metadata, self.package.as_deref())?;
        relax(&workspace, floor, limit, |manifest| {
            dependency_floors(manifest, &host, &self.manifest())
        })
    }
}

pub(crate) fn highest(findings: &[Finding]) -> Option<&Version> {
    findings.iter().map(|finding| &finding.version).max()
}

fn find_manifest() -> anyhow::Result<PathBuf> {
    let dir = env::current_dir()?;
    dir.ancestors()
        .map(|dir| dir.join("Cargo.toml"))
        .find(|path| path.is_file())
        .with_context(|| format!("no Cargo.toml in {} or its parents", dir.display()))
}

/// Crates that belong to the standard library itself can depend on these, which
/// only re-export the real ones.
const STD_WORKSPACE_CRATES: [&str; 3] = [
    "rustc-std-workspace-std",
    "rustc-std-workspace-core",
    "rustc-std-workspace-alloc",
];

fn source_package(package: &Package) -> SourcePackage {
    let features = default_features(package);
    let targets: Vec<&Target> = package
        .targets
        .iter()
        .filter(|target| is_built(target, &features))
        .collect();
    let dependencies = || {
        let dependencies = package.dependencies.iter();
        dependencies.filter(|dependency| dependency.kind != DependencyKind::Development)
    };
    let rustversion_crates = dependencies()
        .filter(|dependency| dependency.name == "rustversion")
        .filter_map(|dependency| Some(dependency.rename.as_ref()?.replace('-', "_")))
        .collect();
    let renamed_crates = dependencies()
        .filter(|dependency| !STD_WORKSPACE_CRATES.contains(&dependency.name.as_str()))
        .map(crate_name)
        .filter(|name| STD_CRATES.contains(&name.as_str()))
        .collect();
    SourcePackage {
        edition_2015: targets.iter().any(|t| t.edition == Edition::E2015),
        renamed_crates,
        rustversion_crates,
        targets: targets.iter().map(|t| t.src_path.clone().into()).collect(),
    }
}

/// Returns the name of a dependency in the code. The library of a package can
/// have another name than the package, which is only visible for a path.
fn crate_name(dependency: &Dependency) -> String {
    let library = || {
        let manifest = dependency.path.as_ref()?.join("Cargo.toml");
        let manifest: toml::Table = fs::read_to_string(manifest).ok()?.parse().ok()?;
        Some(manifest.get("lib")?.get("name")?.as_str()?.to_string())
    };
    let renamed = dependency.rename.clone().or_else(library);
    renamed.unwrap_or_else(|| dependency.name.clone())
}

/// Lists the features that are enabled by default.
fn default_features(package: &Package) -> BTreeSet<&str> {
    let mut enabled = BTreeSet::new();
    let mut open = vec!["default"];
    while let Some(feature) = open.pop() {
        if !enabled.insert(feature) {
            continue;
        }
        open.extend(
            package
                .features
                .get(feature)
                .into_iter()
                .flatten()
                .map(String::as_str),
        );
        // `a/b` also enables the optional dependency `a`, but `a?/b` does not.
        let dependency = feature.split_once('/').map(|(name, _)| name);
        open.extend(dependency.filter(|name| is_optional(package, name)));
    }
    enabled
}

/// Returns whether `name` stands for an optional dependency in the manifest.
fn is_optional(package: &Package, name: &str) -> bool {
    package.dependencies.iter().any(|dependency| {
        dependency.optional && dependency.rename.as_ref().unwrap_or(&dependency.name) == name
    })
}

/// Returns whether a plain `cargo build` compiles this target.
fn is_built(target: &Target, features: &BTreeSet<&str>) -> bool {
    let is_test = target.kind.iter().any(|kind| {
        matches!(
            kind,
            TargetKind::Bench | TargetKind::Example | TargetKind::Test | TargetKind::Unknown(_)
        )
    });
    let mut required = target.required_features.iter();
    !is_test && required.all(|feature| features.contains(feature.as_str()))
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
/// claims, not evidence. The location is `source`, which determines the versions.
fn dependency_floors(manifest: &Path, host: &str, source: &Path) -> anyhow::Result<Vec<Finding>> {
    let metadata = MetadataCommand::new()
        .manifest_path(manifest)
        .other_options(["--locked", "--filter-platform", host].map(String::from))
        .exec()?;
    let members: BTreeSet<PackageKey> = metadata
        .workspace_packages()
        .iter()
        .map(|p| (p.name.to_string(), p.version.clone()))
        .collect();
    // A virtual workspace has no root.
    let root = metadata.resolve.as_ref().and_then(|r| r.root.as_ref());
    let package = root.map(|id| package_spec(&metadata[id]));
    let used = used_packages(manifest, package.as_deref(), host, &members)?;

    let mut findings = Vec::new();
    for ((name, version), origins) in used {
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
                label: format!("dependency {name} {version}{}", origin(&origins)),
                location: Location {
                    file: source.to_path_buf(),
                    line: None,
                },
            });
        }
    }
    Ok(findings)
}

/// The name and version of a package.
type PackageKey = (String, Version);

/// Describes the direct dependencies that need an indirect one.
fn origin(names: &BTreeSet<String>) -> String {
    let Some(first) = names.first() else {
        return String::new();
    };
    match names.len() - 1 {
        0 => format!(" (from {first})"),
        1 => format!(" (from {first} and 1 other)"),
        others => format!(" (from {first} and {others} others)"),
    }
}

/// Returns an argument for `--package` that only matches `package`.
fn package_spec(package: &Package) -> String {
    // Before Cargo 1.77, an id was not a valid argument.
    match package.id.repr.contains(' ') {
        true => format!("{}:{}", package.name, package.version),
        false => package.id.repr.clone(),
    }
}

/// Lists the packages in a normal build of `package`, or of the whole workspace,
/// for `host` with default features.
///
/// The value names the direct dependencies that need the package, and is empty
/// if it is one itself. Direct means declared by any of the workspace `members`.
///
/// The graph in `cargo metadata` is not enough. It also contains dependencies
/// that only dev-dependencies or other workspace members enable.
fn used_packages(
    manifest: &Path,
    package: Option<&str>,
    host: &str,
    members: &BTreeSet<PackageKey>,
) -> anyhow::Result<BTreeMap<PackageKey, BTreeSet<String>>> {
    let mut command = cargo();
    command
        .args(["tree", "--locked", "--edges", "normal,build"])
        .args(["--prefix", "depth", "--format", "{p}", "--target", host])
        .arg("--manifest-path")
        .arg(manifest);
    // Without either, Cargo selects the default members.
    match package {
        Some(package) => command.args(["--package", package]),
        None => command.arg("--workspace"),
    };

    // Cargo lists the dependencies of a package only once, so the lines have to
    // be joined into a graph first.
    let mut graph: BTreeMap<PackageKey, BTreeSet<PackageKey>> = BTreeMap::new();
    let mut parents: Vec<PackageKey> = Vec::new();
    for (depth, package) in output(&mut command)?.lines().filter_map(parse_tree_line) {
        parents.truncate(depth);
        if let Some(parent) = parents.last() {
            let dependencies = graph.entry(parent.clone()).or_default();
            dependencies.insert(package.clone());
        }
        graph.entry(package.clone()).or_default();
        parents.push(package);
    }

    let direct: BTreeSet<&PackageKey> = graph
        .iter()
        .filter(|(package, _)| members.contains(*package))
        .flat_map(|(_, dependencies)| dependencies)
        .collect();
    let mut used: BTreeMap<PackageKey, BTreeSet<String>> = graph
        .keys()
        .map(|package| (package.clone(), BTreeSet::new()))
        .collect();
    for origin in direct.iter().filter(|package| !members.contains(**package)) {
        let mut seen = BTreeSet::new();
        let mut open = vec![*origin];
        while let Some(package) = open.pop() {
            if !seen.insert(package) {
                continue;
            }
            open.extend(&graph[package]);
            if !direct.contains(package) {
                used.entry(package.clone())
                    .or_default()
                    .insert(origin.0.clone());
            }
        }
    }
    Ok(used)
}

/// Parses a line such as `2name v1.2.3 (source) (*)`, which starts with the depth.
fn parse_tree_line(line: &str) -> Option<(usize, PackageKey)> {
    let start = line.find(|c: char| !c.is_ascii_digit())?;
    let (depth, package) = line.split_at(start);
    let mut words = package.split_whitespace();
    let name = words.next()?;
    let version = words.next()?.strip_prefix('v')?;
    let package = (name.to_string(), Version::parse(version).ok()?);
    Some((depth.parse().ok()?, package))
}

fn host() -> anyhow::Result<String> {
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
    output(Command::new(rustc).arg("-vV"))?
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(String::from)
        .context("rustc did not report its host")
}

pub(crate) fn cargo() -> Command {
    Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

pub(crate) fn output(command: &mut Command) -> anyhow::Result<String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command
        .output()
        .with_context(|| format!("could not run {program}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        // Warnings and progress messages come before the error.
        let error = stderr.split_once("error: ").map_or(&*stderr, |(_, e)| e);
        bail!("{}", error.trim());
    }
    Ok(String::from_utf8(output.stdout)?)
}
