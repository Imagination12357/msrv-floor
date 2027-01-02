use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use anyhow::Context;
use semver::Version;
use serde::Deserialize;

use crate::project::{Project, finished, highest};
use crate::rules::{keep_certain, scan};
use crate::walk::{Skipped, walk};

/// Stabilization versions of language features and standard library APIs.
#[derive(Debug)]
pub struct Table {
    /// The Rust release the table was generated from.
    pub rust: Version,
    pub features: HashMap<String, Version>,
    pub apis: HashMap<String, Version>,
}

impl Table {
    /// Parses a TOML table. Unknown keys are ignored so that older tools can
    /// read newer tables.
    pub fn parse(toml: &str) -> anyhow::Result<Table> {
        let raw: RawTable = toml::from_str(toml)?;
        Ok(Table {
            rust: raw.rust,
            features: raw
                .feature
                .into_iter()
                .map(|f| (f.name, f.version))
                .collect(),
            apis: raw.api.into_iter().map(|a| (a.path, a.version)).collect(),
        })
    }
}

#[derive(Deserialize)]
struct RawTable {
    rust: Version,
    #[serde(default)]
    feature: Vec<RawFeature>,
    #[serde(default)]
    api: Vec<RawApi>,
}

#[derive(Deserialize)]
struct RawFeature {
    name: String,
    version: Version,
}

#[derive(Deserialize)]
struct RawApi {
    path: String,
    version: Version,
}

/// Where a requirement was found.
#[derive(Debug)]
pub struct Location {
    pub file: PathBuf,
    pub line: Option<u32>,
}

/// Evidence that the project needs at least `version`.
#[derive(Debug)]
pub struct Finding {
    pub version: Version,
    pub label: String,
    pub location: Location,
}

/// Everything found in a project.
#[derive(Debug)]
pub struct Analysis {
    /// The workspace root.
    pub root: PathBuf,
    pub findings: Vec<Finding>,
    /// Number of code parts that were ignored because of `cfg`, `cfg_attr` or an
    /// attribute of the `rustversion` crate.
    pub skipped_cfg: usize,
    pub warnings: Vec<String>,
}

/// Which dependency versions count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dependencies {
    /// Leave them out.
    Ignored,
    /// Use the versions in `Cargo.lock`.
    Locked,
    /// Look for older versions than those in `Cargo.lock`.
    Relaxed,
}

/// Analyzes the member with the manifest `package`, or all of them together.
///
/// Problems with single files or with dependencies become warnings.
pub fn analyze(
    project: &Project,
    package: Option<&Path>,
    dependencies: Dependencies,
    table: &Table,
) -> Analysis {
    let mut findings = project.edition_floors(package);
    let mut warnings = Vec::new();
    let count = dependencies != Dependencies::Ignored && project.has_dependencies(package);
    let skipped = thread::scope(|scope| {
        // Cargo can read the lock file during the scan.
        let read = || project.locked_dependencies(package);
        let thread = count.then(|| thread::Builder::new().spawn_scoped(scope, read));
        let mut skipped = Skipped::default();
        let mut seen = HashSet::new();
        for package in project.sources(package) {
            let mut found = Vec::new();
            let hidden = walk(&package, &mut seen, &mut skipped, |file| {
                found.extend(scan(&file, table));
            });
            findings.extend(keep_certain(found, &hidden));
        }
        if let Some(thread) = thread {
            let locked = thread.map_or_else(|_| read(), |thread| finished(thread.join()));
            let relax = dependencies == Dependencies::Relaxed;
            let floor = highest(&findings);
            let (found, problems) = project.dependencies(package, locked, floor, relax);
            findings.extend(found);
            warnings.extend(problems);
        }
        skipped
    });
    warnings.extend(skipped.warnings);
    Analysis {
        root: project.root().to_path_buf(),
        findings,
        skipped_cfg: skipped.cfg,
        warnings,
    }
}

/// More do not help, because the processes of Cargo already use several cores.
const MAX_THREADS: usize = 4;

/// The usual size for the main thread on Linux. The default for other threads is
/// smaller, and deeply nested code needs a large stack.
const STACK_SIZE: usize = 8 << 20;

/// Analyzes each of the members with these manifests on its own. The results have
/// the same order.
pub fn analyze_members(
    project: &Project,
    manifests: &[&Path],
    dependencies: Dependencies,
    table: &Table,
) -> anyhow::Result<Vec<Analysis>> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut results = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(manifest) = manifests.get(index) else {
                return results;
            };
            let analysis = analyze(project, Some(manifest), dependencies, table);
            results.push((index, analysis));
        }
    };
    let mut results = thread::scope(|scope| {
        let threads = (0..manifests.len().min(MAX_THREADS))
            .map(|_| {
                let builder = thread::Builder::new().stack_size(STACK_SIZE);
                builder.spawn_scoped(scope, work)
            })
            .collect::<io::Result<Vec<_>>>()
            .context("could not start a thread")?;
        let results = threads
            .into_iter()
            .flat_map(|thread| finished(thread.join()));
        anyhow::Ok(results.collect::<Vec<_>>())
    })?;
    results.sort_by_key(|(index, _)| *index);
    Ok(results.into_iter().map(|(_, analysis)| analysis).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_table_and_ignores_unknown_keys() {
        let t = Table::parse(
            r#"
            rust = "1.99.0"
            future_key = 1
            [[feature]]
            name = "let_else"
            version = "1.65.0"
            extra = true
            "#,
        )
        .unwrap();
        assert_eq!(t.features["let_else"], Version::new(1, 65, 0));
    }
}
