use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use cargo_msrv_floor::{Table, analyze};
use tempfile::TempDir;

/// Runs the tool like Cargo does for `cargo msrv-floor`.
fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-msrv-floor"))
        .arg("msrv-floor")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn project(edition: &str, lib: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let manifest = format!("[package]\nname = \"a\"\nedition = \"{edition}\"\n");
    fs::write(dir.path().join("Cargo.toml"), manifest).unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/lib.rs"), lib).unwrap();
    dir
}

fn stdout(output: &Output) -> &str {
    std::str::from_utf8(&output.stdout).unwrap()
}

#[test]
fn analyzes_sources_and_metadata() {
    let dir = project(
        "2021",
        "mod broken; #[cfg(x)] fn g() {}\nuse std::sync::LazyLock;",
    );
    fs::write(dir.path().join("src/broken.rs"), "fn {").unwrap();
    let table = Table::parse(
        r#"
        rust = "1.99.0"
        api = [{ path = "std::sync::LazyLock", version = "1.80.0" }]
        "#,
    )
    .unwrap();
    let analysis = analyze(Some(&dir.path().join("Cargo.toml")), false, &table).unwrap();
    let mut labels: Vec<_> = analysis.findings.iter().map(|f| f.label.as_str()).collect();
    labels.sort();
    assert_eq!(labels, ["edition 2021", "std::sync::LazyLock"]);
    assert_eq!(analysis.skipped_cfg, 1);
    // The broken module.
    assert_eq!(analysis.warnings.len(), 1, "{:?}", analysis.warnings);
}

#[test]
fn cli_prints_report_and_sends_warnings_to_stderr() {
    let dir = project("2021", "mod missing;");
    let from_dir = run(&dir.path().join("src"), &[]);
    let manifest = dir.path().join("Cargo.toml");
    let from_path = run(
        Path::new("."),
        &["--manifest-path", manifest.to_str().unwrap(), "--top", "1"],
    );
    for output in [from_dir, from_path] {
        assert!(output.status.success());
        let stdout = stdout(&output);
        assert!(
            stdout.starts_with("floor: >= 1.56   (table: Rust "),
            "{stdout}"
        );
        assert!(
            stdout.ends_with("\n\n1.56  edition 2021  Cargo.toml\n"),
            "{stdout}"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.starts_with("warning: "), "{stderr}");
        assert!(stderr.contains("missing"), "{stderr}");
    }
}

#[test]
fn cli_succeeds_without_requirement() {
    let output = run(project("2015", "").path(), &[]);
    assert!(output.status.success());
    assert_eq!(stdout(&output), "floor: no requirement found\n");
}

#[test]
fn cli_exits_nonzero_for_missing_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("Cargo.toml");
    let output = run(dir.path(), &["--manifest-path", manifest.to_str().unwrap()]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(!output.stderr.is_empty());
}

#[test]
fn cli_help_starts_with_project_description() {
    let agents = include_str!("../../../AGENTS.md");
    let description = agents.lines().find_map(|l| l.strip_prefix("> ")).unwrap();
    let output = run(Path::new("."), &["--help"]);
    assert!(output.status.success());
    assert_eq!(stdout(&output).lines().next(), Some(description));
}
