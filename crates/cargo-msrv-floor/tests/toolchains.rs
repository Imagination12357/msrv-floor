use std::path::{Path, PathBuf};
use std::process::Command;

use cargo_msrv_floor::rules::RULES;
use cargo_msrv_floor::{Table, Version};
use tempfile::TempDir;

/// The edition of each sample and the error that a compiler without the feature
/// reports for it.
const SAMPLES: &[(&str, &str, &str)] = &[
    ("let_else", "2021", "E0658"),
    ("generic_associated_types", "2021", "E0658"),
    ("async_fn_in_trait", "2021", "E0706"),
    ("return_position_impl_trait_in_trait", "2021", "E0562"),
    ("inline_const", "2021", "E0658"),
    ("async_closure", "2021", "E0658"),
    ("let_chains", "2024", "E0658"),
];

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/samples/{name}.rs"))
}

/// Returns whether the sample compiles, and the errors.
fn check(name: &str, edition: &str, version: &Version) -> (bool, String) {
    let dir = TempDir::new().unwrap();
    let output = Command::new("rustup")
        .args(["run", &version.to_string(), "rustc"])
        .args(["--crate-type=lib", "--emit=metadata", "--edition", edition])
        .arg("--out-dir")
        .arg(dir.path())
        .arg(sample(name))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.success(), stderr)
}

/// Needs the `X.Y.0` toolchains of every rule's version and the minor before it.
#[test]
#[ignore = "needs several toolchains"]
fn samples_need_exactly_the_version_in_the_table() {
    let table = Table::parse(msrv_floor_table::TABLE).unwrap();
    let names: Vec<&str> = SAMPLES.iter().map(|(name, ..)| *name).collect();
    assert_eq!(names, RULES);
    for (name, edition, error) in SAMPLES {
        let version = &table.features[*name];
        let (success, stderr) = check(name, edition, version);
        assert!(success, "{name} on {version}: {stderr}");

        let previous = Version::new(1, version.minor - 1, 0);
        let (success, stderr) = check(name, edition, &previous);
        assert!(!success, "{name} compiles on {previous}");
        assert!(
            stderr.contains(&format!("error[{error}]")),
            "{name} on {previous}: {stderr}"
        );
    }
}
