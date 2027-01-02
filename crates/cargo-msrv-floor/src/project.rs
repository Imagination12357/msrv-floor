//! Reads the targets, editions and dependencies of a project through Cargo.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use anyhow::{Context, anyhow, bail};
use cargo_metadata::{Dependency, DependencyKind, Edition, Metadata, MetadataCommand};
use cargo_metadata::{Package, Target, TargetKind};
use semver::Version;

use crate::analysis::{Finding, Location};
use crate::relax::{Workspace, relax};
use crate::rules::STD_CRATES;
use crate::walk::SourcePackage;

/// A workspace and what Cargo says about it. Every member shares one value, so
/// that Cargo is asked only once.
pub struct Project {
    /// The workspace without dependencies.
    metadata: Metadata,
    /// The manifest of the selected package, or `None` for a virtual workspace.
    package: Option<PathBuf>,
    host: OnceLock<Result<String, String>>,
    /// The workspace with the dependencies in `Cargo.lock`.
    locked: OnceLock<Result<Metadata, String>>,
}

/// A package of the project and the Rust version that it claims to support.
#[derive(Debug)]
pub struct Member {
    pub name: String,
    pub manifest: PathBuf,
    pub rust_version: Option<Version>,
}

/// In the methods, `package` is the manifest of a member, or `None` for all.
impl Project {
    /// Reads the workspace of `manifest_path`. Without a path, the manifest is
    /// searched like Cargo does.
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
        let package = metadata
            .workspace_packages()
            .iter()
            .find(|p| fs::canonicalize(&p.manifest_path).is_ok_and(|path| path == canonical))
            .map(|package| package.manifest_path.clone().into());
        Ok(Project {
            metadata,
            package,
            host: OnceLock::new(),
            locked: OnceLock::new(),
        })
    }

    /// The workspace root.
    pub fn root(&self) -> &Path {
        self.metadata.workspace_root.as_std_path()
    }

    /// The manifest of the package that the user selected, or `None` if it is a
    /// virtual workspace.
    pub fn package(&self) -> Option<&Path> {
        self.package.as_deref()
    }

    /// Lists the selected package, or every member of a virtual workspace.
    pub fn members(&self) -> Vec<Member> {
        self.packages(self.package())
            .iter()
            .map(|package| Member {
                name: package.name.to_string(),
                manifest: package.manifest_path.clone().into(),
                rust_version: package.rust_version.clone(),
            })
            .collect()
    }

    pub fn sources(&self, package: Option<&Path>) -> Vec<SourcePackage> {
        let packages = self.packages(package);
        packages.iter().map(|p| source_package(p)).collect()
    }

    /// Returns the requirements of the editions.
    pub fn edition_floors(&self, package: Option<&Path>) -> Vec<Finding> {
        let packages = self.packages(package);
        packages.iter().filter_map(|p| edition_floor(p)).collect()
    }

    /// Returns the requirements of the dependencies, and warnings about problems.
    ///
    /// The versions come from the lock file. With `relax`, older ones that the
    /// manifests allow are tried if the locked ones need more than `floor`, the
    /// highest requirement so far.
    pub fn dependencies(
        &self,
        package: Option<&Path>,
        floor: Option<&Version>,
        relax: bool,
    ) -> (Vec<Finding>, Vec<String>) {
        if !self.has_dependencies(package) {
            return (Vec::new(), Vec::new());
        }
        let locked = match self.locked_dependencies(package) {
            Ok(locked) => locked,
            Err(locked) if relax => {
                return match self.relaxed_dependencies(package, floor, None) {
                    Ok(relaxed) => (relaxed, Vec::new()),
                    Err(error) => {
                        let warning = format!("skipped dependencies: {locked:#}; {error:#}");
                        (Vec::new(), vec![warning])
                    }
                };
            }
            Err(error) => {
                let warning = format!("skipped dependencies, try --relax-deps: {error:#}");
                return (Vec::new(), vec![warning]);
            }
        };
        if !relax || highest(&locked) <= floor {
            return (locked, Vec::new());
        }
        match self.relaxed_dependencies(package, floor, highest(&locked)) {
            Ok(relaxed) if highest(&relaxed) <= highest(&locked) => (relaxed, Vec::new()),
            Ok(_) => (locked, Vec::new()),
            Err(error) => {
                let warning = format!(
                    "used the dependency versions in Cargo.lock, older ones may be possible: {error:#}"
                );
                (locked, vec![warning])
            }
        }
    }

    fn packages(&self, package: Option<&Path>) -> Vec<&Package> {
        let mut packages = self.metadata.workspace_packages();
        packages.retain(|p| package.is_none_or(|path| path == p.manifest_path.as_std_path()));
        packages
    }

    fn has_dependencies(&self, package: Option<&Path>) -> bool {
        self.packages(package)
            .iter()
            .flat_map(|p| &p.dependencies)
            .any(|dependency| dependency.kind != DependencyKind::Development)
    }

    /// The manifest that stands for `package`.
    fn manifest(&self, package: Option<&Path>) -> PathBuf {
        package.map_or_else(|| self.root().join("Cargo.toml"), Path::to_path_buf)
    }

    fn host(&self) -> anyhow::Result<&str> {
        let host = self.host.get_or_init(|| shared(host()));
        host.as_deref().map_err(|error| anyhow!("{error}"))
    }

    fn locked_metadata(&self) -> anyhow::Result<&Metadata> {
        let manifest = self.manifest(self.package());
        let metadata = self
            .locked
            .get_or_init(|| shared(self.host().and_then(|host| metadata(&manifest, host))));
        metadata.as_ref().map_err(|error| anyhow!("{error}"))
    }

    fn locked_dependencies(&self, package: Option<&Path>) -> anyhow::Result<Vec<Finding>> {
        let lock = self.root().join("Cargo.lock");
        if !lock.is_file() {
            bail!("Cargo.lock not found");
        }
        let host = self.host()?;
        let metadata = self.locked_metadata()?;
        let spec = package.and_then(|_| self.packages(package).first().map(|p| package_spec(p)));
        let manifest = self.manifest(package);
        dependency_floors(metadata, &manifest, spec.as_deref(), host, &lock)
    }

    fn relaxed_dependencies(
        &self,
        package: Option<&Path>,
        floor: Option<&Version>,
        limit: Option<&Version>,
    ) -> anyhow::Result<Vec<Finding>> {
        let host = self.host()?;
        let source = self.manifest(package);
        let workspace = Workspace::copy(&self.metadata, package)?;
        relax(&workspace, floor, limit, |manifest| {
            let metadata = metadata(manifest, host)?;
            // A virtual workspace has no root.
            let root = metadata.resolve.as_ref().and_then(|r| r.root.as_ref());
            let spec = root.map(|id| package_spec(&metadata[id]));
            dependency_floors(&metadata, manifest, spec.as_deref(), host, &source)
        })
    }
}

/// Makes an error that several warnings can show.
fn shared<T>(result: anyhow::Result<T>) -> Result<T, String> {
    result.map_err(|error| format!("{error:#}"))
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

/// Reads a workspace with its locked dependencies.
fn metadata(manifest: &Path, host: &str) -> anyhow::Result<Metadata> {
    let metadata = MetadataCommand::new()
        .manifest_path(manifest)
        .other_options(["--locked", "--filter-platform", host].map(String::from))
        .exec()?;
    Ok(metadata)
}

/// Returns the `rust-version` of every dependency that a normal build of
/// `package`, or of the whole workspace, uses. `metadata` describes the workspace
/// of `manifest`.
///
/// Workspace members are left out: their `rust-version` is what the user
/// claims, not evidence. The location is `source`, which determines the versions.
fn dependency_floors(
    metadata: &Metadata,
    manifest: &Path,
    package: Option<&str>,
    host: &str,
    source: &Path,
) -> anyhow::Result<Vec<Finding>> {
    let members: BTreeSet<PackageKey> = metadata
        .workspace_packages()
        .iter()
        .map(|p| (p.name.to_string(), p.version.clone()))
        .collect();
    let used = used_packages(manifest, package, host, &members)?;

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
