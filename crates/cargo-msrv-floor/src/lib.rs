use std::collections::HashMap;
use std::path::PathBuf;

pub mod project;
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
