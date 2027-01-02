//! Looks for older dependency versions that the manifests allow.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use cargo_metadata::Metadata;
use semver::Version;
use tempfile::TempDir;
use toml::{Table, Value};

use crate::analysis::Finding;
use crate::project::{cargo, highest, output};

/// Searches for the lowest target at which Cargo finds a suitable version of
/// every used dependency, and returns the requirements of the best resolution.
///
/// The search starts at `floor`, because a lower result changes nothing. With a
/// target that is too low, Cargo falls back to the newest versions, so a single
/// resolution is not enough. `requirements` reads those of a locked manifest.
pub fn relax(
    workspace: &Workspace,
    floor: Option<&Version>,
    limit: Option<&Version>,
    requirements: impl Fn(&Path) -> anyhow::Result<Vec<Finding>>,
) -> anyhow::Result<Vec<Finding>> {
    let resolve = |target: &Version| {
        workspace.lock(target)?;
        requirements(&workspace.manifest)
    };

    let start = floor.cloned().unwrap_or(Version::new(1, 0, 0));
    let mut best = resolve(&start)?;
    if highest(&best) <= Some(&start) {
        return Ok(best);
    }
    // Minor versions below `low` are too low. `high` is known to be possible.
    let mut low = start.minor;
    // Every step lowers `high`, raises `low` or ends the search. Without any
    // requirement, there is nothing left to lower.
    while let Some(needed) = highest(&best) {
        let high = limit.map_or(needed, |limit| limit.min(needed)).clone();
        let target = if low < high.minor {
            // Stands for the last patch release.
            Version::new(1, low + (high.minor - low) / 2, u64::MAX)
        } else if high.patch > 0 {
            Version::new(1, high.minor, high.patch - 1)
        } else {
            break;
        };
        if target <= start {
            break;
        }
        let found = resolve(&target)?;
        let possible = highest(&found) <= Some(&target);
        if highest(&found) < highest(&best) {
            best = found;
        }
        if !possible {
            if target.minor == high.minor {
                break;
            }
            low = target.minor + 1;
        }
    }
    Ok(best)
}

/// A copy of the manifests of a workspace, without its sources and lock file.
pub struct Workspace {
    dir: TempDir,
    /// The manifest that stands for the analysed one.
    manifest: PathBuf,
    members: Vec<Member>,
}

struct Member {
    /// The directory of the copy.
    dir: PathBuf,
    manifest: Table,
    /// Whether the resolution has to suit this package.
    analysed: bool,
}

impl Workspace {
    /// Copies the workspace for the analysis of one package, or of all members
    /// if `package` is `None`.
    pub fn copy(metadata: &Metadata, package: Option<&Path>) -> anyhow::Result<Self> {
        let version = output(cargo().arg("--version"))?;
        let version = version.split_whitespace().nth(1).unwrap_or_default();
        if Version::parse(version)? < Version::new(1, 84, 0) {
            bail!("Cargo {version} cannot select versions by rust-version");
        }

        let dir = tempfile::tempdir().context("could not create a temporary directory")?;
        let root = metadata.workspace_root.as_std_path();
        // The manifests of the members, and the directories of their copies.
        let manifests: Vec<(&Path, PathBuf)> = metadata
            .workspace_packages()
            .iter()
            .enumerate()
            .map(|(index, package)| {
                let manifest = package.manifest_path.as_std_path();
                let copy = match manifest.parent() == Some(root) {
                    true => dir.path().to_path_buf(),
                    false => dir.path().join(index.to_string()),
                };
                (manifest, copy)
            })
            .collect();
        let mut copies = HashMap::new();
        for (manifest, copy) in &manifests {
            copies.insert(canonical_dir(manifest)?, copy.clone());
        }

        let mut members = Vec::new();
        for (manifest, copy) in &manifests {
            let mut table = read(manifest, &copies)?;
            strip(&mut table)?;
            members.push(Member {
                dir: copy.clone(),
                manifest: table,
                analysed: package.is_none_or(|package| *package == **manifest),
            });
        }
        if members.iter().all(|member| member.dir != dir.path()) {
            members.push(Member {
                dir: dir.path().to_path_buf(),
                manifest: read(&root.join("Cargo.toml"), &copies)?,
                analysed: false,
            });
        }
        let dirs: Vec<Value> = members
            .iter()
            .filter_map(|member| member.dir.strip_prefix(dir.path()).ok()?.to_str())
            .filter(|dir| !dir.is_empty())
            .map(Value::from)
            .collect();
        for member in members.iter_mut().filter(|m| m.dir == dir.path()) {
            let workspace = member
                .manifest
                .entry("workspace")
                .or_insert_with(|| Table::new().into())
                .as_table_mut()
                .context("invalid workspace")?;
            workspace.remove("exclude");
            workspace.remove("default-members");
            workspace.insert("members".to_string(), dirs.clone().into());
        }

        let manifest = manifests
            .iter()
            .find(|(manifest, _)| Some(*manifest) == package)
            .map_or(dir.path(), |(_, copy)| copy)
            .join("Cargo.toml");
        Ok(Workspace {
            dir,
            manifest,
            members,
        })
    }

    /// Selects dependency versions, preferring those that support `target`.
    fn lock(&self, target: &Version) -> anyhow::Result<()> {
        for member in &self.members {
            let mut manifest = member.manifest.clone();
            if let Some(package) = manifest.get_mut("package").and_then(Value::as_table_mut) {
                if member.analysed {
                    package.insert("rust-version".to_string(), target.to_string().into());
                }
                fs::create_dir_all(&member.dir)?;
                fs::write(member.dir.join("lib.rs"), "")?;
                fs::write(member.dir.join("build.rs"), "")?;
            }
            fs::write(member.dir.join("Cargo.toml"), toml::to_string(&manifest)?)?;
        }
        let mut command = cargo();
        command
            .args(["generate-lockfile", "--manifest-path"])
            .arg(self.dir.path().join("Cargo.toml"))
            .env("CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS", "fallback")
            // Without a network, retries only delay the use of the lock file.
            .env("CARGO_NET_RETRY", "0");
        output(&mut command)?;
        Ok(())
    }
}

fn canonical_dir(manifest: &Path) -> anyhow::Result<PathBuf> {
    let dir = manifest.parent().context("manifest without a directory")?;
    Ok(fs::canonicalize(dir)?)
}

/// Reads a manifest and points its path dependencies to the copied members, or
/// to the original directory.
fn read(manifest: &Path, copies: &HashMap<PathBuf, PathBuf>) -> anyhow::Result<Table> {
    let mut table: Table = fs::read_to_string(manifest)?.parse()?;
    let dir = manifest.parent().context("manifest without a directory")?;
    for dependencies in dependency_tables(&mut table) {
        for (_, dependency) in dependencies.iter_mut() {
            let Some(Value::String(path)) = dependency.get_mut("path") else {
                continue;
            };
            let original = dir.join(&*path);
            let copy = copies.get(&fs::canonicalize(&original)?);
            let target = copy.unwrap_or(&original);
            *path = target.to_str().context("path is not Unicode")?.to_string();
        }
    }
    Ok(table)
}

/// Lists the tables of a manifest that map names to dependencies.
fn dependency_tables(manifest: &mut Table) -> Vec<&mut Table> {
    let mut tables = Vec::new();
    for (key, value) in manifest.iter_mut() {
        let Some(table) = value.as_table_mut() else {
            continue;
        };
        match key.as_str() {
            "dependencies" | "dev-dependencies" | "dev_dependencies" | "build-dependencies"
            | "build_dependencies" | "replace" => tables.push(table),
            "workspace" => tables.extend(dependency_tables(table)),
            "patch" => tables.extend(table.iter_mut().filter_map(|(_, v)| v.as_table_mut())),
            "target" => {
                let targets = table.iter_mut().filter_map(|(_, v)| v.as_table_mut());
                tables.extend(targets.flat_map(dependency_tables));
            }
            _ => {}
        }
    }
    tables
}

/// Removes what needs source files, the dev-dependencies and the claimed
/// `rust-version`. A build script is only needed for `links`, which Cargo allows
/// once per native library.
fn strip(manifest: &mut Table) -> anyhow::Result<()> {
    remove_dev_dependencies(manifest);
    let package = manifest
        .get_mut("package")
        .and_then(Value::as_table_mut)
        .context("manifest without a package")?;
    for key in ["default-run", "readme", "rust-version", "workspace"] {
        package.remove(key);
    }
    let build = match package.contains_key("links") {
        true => "build.rs".into(),
        false => false.into(),
    };
    package.insert("build".to_string(), build);

    let mut lib = Table::new();
    lib.insert("path".to_string(), "lib.rs".into());
    // Cargo selects the features of a procedural macro's dependencies separately.
    let old = manifest.remove("lib");
    let proc_macro = old.and_then(|lib| {
        let value = lib.get("proc-macro").or_else(|| lib.get("proc_macro"));
        value.cloned()
    });
    if let Some(proc_macro) = proc_macro {
        lib.insert("proc-macro".to_string(), proc_macro);
    }
    for key in ["bin", "example", "test", "bench"] {
        manifest.remove(key);
    }
    manifest.insert("lib".to_string(), lib.into());
    Ok(())
}

/// Removes the dev-dependencies, which could need newer versions of the other
/// dependencies than a normal build does.
fn remove_dev_dependencies(manifest: &mut Table) {
    let mut names = BTreeSet::new();
    let mut remove = |table: &mut Table| {
        for key in ["dev-dependencies", "dev_dependencies"] {
            table.remove(key);
        }
        for key in ["dependencies", "build-dependencies", "build_dependencies"] {
            let dependencies = table.get(key).and_then(Value::as_table);
            names.extend(dependencies.into_iter().flat_map(Table::keys).cloned());
        }
    };
    remove(manifest);
    if let Some(targets) = manifest.get_mut("target").and_then(Value::as_table_mut) {
        targets
            .iter_mut()
            .filter_map(|(_, target)| target.as_table_mut())
            .for_each(remove);
    }

    // Cargo rejects `a/b` in a feature if `a` is not a dependency.
    let Some(features) = manifest.get_mut("features").and_then(Value::as_table_mut) else {
        return;
    };
    for (_, feature) in features.iter_mut() {
        if let Some(enabled) = feature.as_array_mut() {
            enabled.retain(|value| {
                let dependency = value.as_str().and_then(|value| value.split_once('/'));
                dependency.is_none_or(|(name, _)| names.contains(name.trim_end_matches('?')))
            });
        }
    }
}
