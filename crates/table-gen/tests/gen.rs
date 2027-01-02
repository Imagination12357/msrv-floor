use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

/// The versions in a table.
struct Table {
    rust: String,
    features: HashMap<String, String>,
    apis: HashMap<String, String>,
}

impl Table {
    fn parse(text: &str) -> Self {
        let table: toml::Table = text.parse().unwrap();
        let string = |table: &toml::Table, key: &str| table[key].as_str().unwrap().to_string();
        let versions = |kind: &str, key: &str| {
            let entries = table[kind].as_array().unwrap().iter();
            entries
                .map(|entry| entry.as_table().unwrap())
                .map(|entry| (string(entry, key), string(entry, "version")))
                .collect()
        };
        Table {
            rust: string(&table, "rust"),
            features: versions("feature", "name"),
            apis: versions("api", "path"),
        }
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn run(json: &[PathBuf], out: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_table-gen"))
        .arg("--json")
        .args(json)
        .arg("--accepted")
        .arg(fixture("accepted.rs"))
        .args(["--rust", "1.99.1", "--out"])
        .arg(out)
        .output()
        .unwrap()
}

/// Generates a table from the fake crates. Returns its text and the output.
fn generate(previous: Option<&str>) -> (String, String) {
    let dir = TempDir::new().unwrap();
    let out = dir.path().join("table.toml");
    if let Some(previous) = previous {
        fs::write(&out, previous).unwrap();
    }
    let json = ["fake_core.json", "fake_alloc.json", "fake_std.json"].map(fixture);
    let output = run(&json, &out);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    (fs::read_to_string(out).unwrap(), stdout)
}

fn table() -> Table {
    Table::parse(&generate(None).0)
}

/// Lists `path version` for the APIs below `prefix`, sorted.
fn apis(table: &Table, prefix: &str) -> Vec<String> {
    let mut apis: Vec<String> = table
        .apis
        .iter()
        .filter_map(|(path, version)| Some(format!("{} {version}", path.strip_prefix(prefix)?)))
        .collect();
    apis.sort();
    apis
}

#[test]
fn extracts_accepted_features() {
    let table = table();
    let mut features: Vec<_> = table
        .features
        .iter()
        .map(|(name, version)| format!("{name} {version}"))
        .collect();
    features.sort();
    assert_eq!(
        features,
        [
            "async_closure 1.85.0",
            "dotdoteq_in_patterns 1.26.0",
            "let_else 1.65.0"
        ]
    );
}

#[test]
fn extracts_stable_items_and_variants() {
    assert_eq!(
        apis(&table(), "fake_core::"),
        [
            "Kind::New 1.83.0",
            "cycle::again 1.2.0",
            "fake_macro 1.42.0",
            "globbed::from_glob 1.30.0",
            "globbed::from_private 1.31.0",
            "moved::Moved 1.77.0",
            "prelude::rust_2021 1.55.0",
            "sync::Lock 1.5.0",
        ]
    );
}

#[test]
fn follows_cross_crate_reexports_and_globs() {
    let table = table();
    assert_eq!(apis(&table, "fake_std::sync"), [" 1.4.0", "::Lock 1.5.0",]);
    // `fake_std` -> `fake_alloc` -> `fake_core`
    assert_eq!(apis(&table, "fake_std::vec"), ["::InnerLock 1.6.0"]);
    assert_eq!(
        apis(&table, "fake_std::globs"),
        [
            "::New 1.83.0",
            // The lowest of 1.20.0 and 1.30.0.
            "::from_glob 1.20.0",
            "::from_private 1.31.0",
        ]
    );
}

#[test]
fn keeps_older_version_of_moved_item() {
    let table = table();
    assert_eq!(apis(&table, "fake_std::Moved"), [" 1.7.0"]);
}

#[test]
fn skips_unstable_items() {
    let (text, _) = generate(None);
    for name in [
        "raw",
        "clone",
        "UnstableLock",
        "unstable_module",
        "stable_inside",
        "unstable_use",
        "private::",
    ] {
        assert!(!text.contains(name), "{name}");
    }
}

/// Code for an older Rust can call an extension trait's function with the same
/// name as a newer associated function.
#[test]
fn skips_associated_functions_and_constants() {
    let table = table();
    for path in [
        "fake_core::sync::Lock",
        "fake_std::sync::Lock",
        "fake_std::vec::InnerLock",
        "fake_std::Moved",
    ] {
        assert!(table.apis.contains_key(path), "{path}");
        assert_eq!(apis(&table, &format!("{path}::")), [""; 0], "{path}");
    }
}

/// Some items of the prelude are imported in another way than in Rust 1.0, so
/// they have the version of the new import.
#[test]
fn skips_items_of_the_first_prelude() {
    assert_eq!(apis(&table(), "fake_core::prelude::v1"), [""; 0]);
}

#[test]
fn output_is_sorted_and_parses_with_table() {
    let (text, _) = generate(None);
    assert_eq!(text, generate(None).0);
    assert_eq!(Table::parse(&text).rust, "1.99.1");
    assert!(text.starts_with(
        "rust = \"1.99.1\"\n\n[[feature]]\nname = \"async_closure\"\nversion = \"1.85.0\"\n"
    ));
    for key in ["name = ", "path = "] {
        let names: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix(key)).collect();
        assert!(names.len() > 1 && names.is_sorted(), "{names:?}");
    }
}

#[test]
fn lists_new_features() {
    let (_, stdout) = generate(None);
    assert_eq!(stdout, "async_closure\ndotdoteq_in_patterns\nlet_else\n");
    let previous = "rust = \"1.98.0\"\n\
        [[feature]]\nname = \"dotdoteq_in_patterns\"\nversion = \"1.26.0\"\n";
    let (_, stdout) = generate(Some(previous));
    assert_eq!(stdout, "async_closure\nlet_else\n");
}

#[test]
fn rejects_other_json_format() {
    let dir = TempDir::new().unwrap();
    let json = dir.path().join("core.json");
    fs::write(&json, r#"{"format_version": 62, "new_field": []}"#).unwrap();
    let out = dir.path().join("table.toml");
    let output = run(&[json], &out);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("format 62"), "{stderr}");
    assert!(stderr.contains("61"), "{stderr}");
    assert!(!out.exists());
}
