use std::fs;

use crate::analysis::{Dependencies, Table, analyze};
use crate::project::Project;

#[test]
fn analyzes_sources_and_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, text: &str| fs::write(dir.path().join(path), text).unwrap();
    write(
        "Cargo.toml",
        "[package]\nname = \"a\"\nedition = \"2021\"\n",
    );
    fs::create_dir(dir.path().join("src")).unwrap();
    write(
        "src/lib.rs",
        "mod broken; #[cfg(x)] fn g() {}\nuse std::sync::LazyLock;",
    );
    write("src/broken.rs", "fn {");
    let table = Table::parse(
        r#"
        rust = "1.99.0"
        api = [{ path = "std::sync::LazyLock", version = "1.80.0" }]
        "#,
    )
    .unwrap();
    let project = Project::load(Some(&dir.path().join("Cargo.toml")), true).unwrap();
    let analysis = analyze(&project, project.package(), Dependencies::Locked, &table);
    let mut labels: Vec<_> = analysis.findings.iter().map(|f| f.label.as_str()).collect();
    labels.sort();
    assert_eq!(labels, ["edition 2021", "std::sync::LazyLock"]);
    assert_eq!(analysis.skipped_cfg, 1);
    // The broken module.
    assert_eq!(analysis.warnings.len(), 1, "{:?}", analysis.warnings);
}
