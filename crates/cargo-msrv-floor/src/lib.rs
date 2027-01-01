use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub mod project;
mod relax;
pub mod rules;
pub mod walk;

pub use semver::Version;
use serde::Deserialize;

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

/// Analyzes the project of `manifest_path`, or of the current directory.
///
/// Problems with single files or with dependencies become warnings.
pub fn analyze(
    manifest_path: Option<&Path>,
    dependencies: Dependencies,
    table: &Table,
) -> anyhow::Result<Analysis> {
    let mut project = project::load(manifest_path)?;
    let walk = walk::walk(&project.packages);
    for file in &walk.files {
        project.findings.extend(rules::scan(file, table));
    }
    if dependencies != Dependencies::Ignored {
        let floor = project::highest(&project.findings).cloned();
        project.add_dependencies(floor.as_ref(), dependencies == Dependencies::Relaxed);
    }
    let mut analysis = Analysis {
        root: project.root,
        findings: project.findings,
        skipped_cfg: walk.skipped_cfg,
        warnings: project.warnings,
    };
    analysis.warnings.extend(walk.warnings);
    Ok(analysis)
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
