use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use semver::Version;
use tempfile::TempDir;

use crate::analysis::Finding;
use crate::project::{Project, highest, without_lock_messages};
use crate::walk::SourcePackage;

/// What the tool reads from a project.
struct Loaded {
    root: PathBuf,
    packages: Vec<SourcePackage>,
    /// Requirements of the editions and dependencies.
    findings: Vec<Finding>,
    warnings: Vec<String>,
}

/// Projects that only use path dependencies, so that nothing is downloaded.
struct Fixture(TempDir);

impl Fixture {
    fn new(files: &[(&str, &str)]) -> Self {
        let fixture = Fixture(tempfile::tempdir().unwrap());
        for (path, content) in files {
            fixture.write(path, content);
        }
        fixture
    }

    fn path(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    /// Writes a file. A manifest also gets an empty library.
    fn write(&self, path: &str, content: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        if path.ends_with("Cargo.toml") && content.contains("[package]") {
            let src = path.with_file_name("src");
            fs::create_dir_all(&src).unwrap();
            fs::write(src.join("lib.rs"), "").unwrap();
        }
    }

    fn lock(self, manifest: &str) -> Self {
        let status = Command::new(env!("CARGO"))
            .args([
                "generate-lockfile",
                "--offline",
                "--quiet",
                "--manifest-path",
            ])
            .arg(self.path(manifest))
            .status()
            .unwrap();
        assert!(status.success());
        self
    }

    /// Loads a project with relaxed dependencies.
    fn load(&self, manifest: &str) -> Loaded {
        self.load_with(manifest, true)
    }

    /// Loads a project and checks that no file was created or changed.
    fn load_with(&self, manifest: &str, relax: bool) -> Loaded {
        let before = snapshot(self.0.path());
        let project = self.project(manifest);
        let package = project.package();
        let mut findings = project.edition_floors(package);
        let mut warnings = Vec::new();
        if project.has_dependencies(package) {
            let locked = project.locked_dependencies(package);
            let floor = highest(&findings);
            let (found, problems) = project.dependencies(package, locked, floor, relax);
            findings.extend(found);
            warnings.extend(problems);
        }
        assert!(before == snapshot(self.0.path()), "files were modified");
        Loaded {
            root: project.root().to_path_buf(),
            packages: project.sources(package),
            findings,
            warnings,
        }
    }

    fn project(&self, manifest: &str) -> Project {
        Project::load(Some(&self.path(manifest)), false).unwrap()
    }

    fn packages(&self, manifest: &str) -> Vec<SourcePackage> {
        let project = self.project(manifest);
        project.sources(project.package())
    }
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(snapshot(&path));
        } else {
            files.insert(path.clone(), fs::read(path).unwrap());
        }
    }
    files
}

fn package(name: &str, rest: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{rest}")
}

/// A package outside the analysed workspace.
fn external(name: &str, rest: &str) -> String {
    format!("{}\n[workspace]\n", package(name, rest))
}

fn labels(project: &Loaded) -> BTreeSet<(&str, String)> {
    project
        .findings
        .iter()
        .map(|f| (f.label.as_str(), f.version.to_string()))
        .collect()
}

#[track_caller]
fn assert_labels(project: &Loaded, expected: &[(&str, &str)]) {
    let expected = expected.iter().map(|(l, v)| (*l, v.to_string())).collect();
    assert_eq!(labels(project), expected, "{:?}", project.warnings);
}

#[test]
fn reports_edition_floor() {
    for (edition, expected) in [
        ("2015", None),
        ("2018", Some(Version::new(1, 31, 0))),
        ("2021", Some(Version::new(1, 56, 0))),
        ("2024", Some(Version::new(1, 85, 0))),
    ] {
        let manifest = package(
            "a",
            &format!("edition = \"{edition}\"\nrust-version = \"1.90\""),
        );
        let fixture = Fixture::new(&[("Cargo.toml", &manifest)]).lock("Cargo.toml");
        let project = fixture.load("Cargo.toml");
        let versions: Vec<_> = project.findings.iter().map(|f| f.version.clone()).collect();
        assert_eq!(versions, Vec::from_iter(expected), "{edition}");
        for finding in &project.findings {
            assert_eq!(finding.label, format!("edition {edition}"));
            assert!(finding.location.file.ends_with("Cargo.toml"));
        }
        assert!(project.warnings.is_empty(), "{:?}", project.warnings);
    }
}

#[test]
fn lists_only_built_targets() {
    let manifest = package(
        "a",
        "edition = \"2021\"\n[features]\nf = []\n[[bin]]\nname = \"gated\"\nrequired-features = [\"f\"]",
    );
    let fixture = Fixture::new(&[
        ("Cargo.toml", &manifest),
        ("build.rs", ""),
        ("src/main.rs", ""),
        ("src/bin/tool.rs", ""),
        ("src/bin/gated.rs", ""),
        ("tests/t.rs", ""),
        ("examples/e.rs", ""),
        ("benches/b.rs", ""),
    ]);
    let project = fixture.load("Cargo.toml");
    let targets: BTreeSet<_> = project.packages[0]
        .targets
        .iter()
        .map(|t| t.strip_prefix(&project.root).unwrap().to_path_buf())
        .collect();
    let expected = ["build.rs", "src/bin/tool.rs", "src/lib.rs", "src/main.rs"];
    assert_eq!(targets, expected.iter().map(PathBuf::from).collect());
}

#[test]
fn lists_binaries_that_default_features_enable() {
    let bin = |name: &str, features: &str| {
        format!(
            "[[bin]]\nname = \"{name}\"\npath = \"{name}.rs\"\nrequired-features = {features}\n"
        )
    };
    let manifest = [
        package("a", "edition = \"2021\"\n"),
        "[features]\ndefault = [\"f\", \"weak?/x\", \"strong/x\", \"plain/x\"]\nf = [\"g\"]\ng = []\noff = []\nplain = []\n"
            .into(),
        "[dependencies]\nweak = { path = \"../dep\", package = \"dep\", optional = true }\n".into(),
        "strong = { path = \"../dep\", package = \"dep\", optional = true }\n".into(),
        "plain = { path = \"../dep\", package = \"dep\" }\n".into(),
        bin("on", "[\"f\", \"g\"]"),
        bin("on_dependency", "[\"strong\"]"),
        bin("off", "[\"f\", \"off\"]"),
        bin("off_dependency", "[\"weak\"]"),
        // The feature of this name is not related to the dependency.
        bin("off_feature", "[\"plain\"]"),
    ]
    .concat();
    let fixture = Fixture::new(&[
        ("a/Cargo.toml", &manifest),
        ("dep/Cargo.toml", &external("dep", "[features]\nx = []")),
    ]);
    let packages = fixture.packages("a/Cargo.toml");
    let targets: BTreeSet<_> = packages[0]
        .targets
        .iter()
        .map(|t| t.file_stem().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(targets, BTreeSet::from(["lib", "on", "on_dependency"]));
}

#[test]
fn reads_what_changes_the_meaning_of_std_names() {
    let manifest = package(
        "a",
        r#"
        [dependencies]
        core = { package = "poly", path = "../poly" }
        std = { package = "rustc-std-workspace-std", path = "../std" }
        [dev-dependencies]
        alloc = { package = "poly", path = "../poly" }
        "#,
    );
    let fixture = Fixture::new(&[
        ("a/Cargo.toml", &manifest),
        ("b/Cargo.toml", &package("b", "edition = \"2018\"")),
    ]);
    let a = &fixture.packages("a/Cargo.toml")[0];
    assert_eq!(a.renamed_crates, ["core"]);
    assert!(a.edition_2015);
    let b = &fixture.packages("b/Cargo.toml")[0];
    assert!(b.renamed_crates.is_empty());
    assert!(!b.edition_2015);
}

/// Code uses the name of the library, unless the dependency is renamed.
#[test]
fn reads_library_names_of_path_dependencies() {
    let manifest = package(
        "a",
        r#"
        [dependencies]
        poly = { path = "../poly" }
        other = { package = "std-like", path = "../std-like" }
        alloc = { path = "../alloc" }
        missing = { path = "../missing" }
        "#,
    );
    let fixture = Fixture::new(&[
        ("a/Cargo.toml", &manifest),
        (
            "poly/Cargo.toml",
            &external("poly", "[lib]\nname = \"core\""),
        ),
        (
            "std-like/Cargo.toml",
            &external("std-like", "[lib]\nname = \"std\""),
        ),
        (
            "alloc/Cargo.toml",
            &external("alloc", "[lib]\nname = \"my_alloc\""),
        ),
    ]);
    let packages = fixture.packages("a/Cargo.toml");
    assert_eq!(packages[0].renamed_crates, ["core"]);
}

#[test]
fn reads_other_names_of_rustversion() {
    let manifest = package(
        "a",
        r#"
        [dependencies]
        rustversion = "1"
        [build-dependencies]
        rustversion-compat = { package = "rustversion", version = "1" }
        [dev-dependencies]
        dev = { package = "rustversion", version = "1" }
        "#,
    );
    let fixture = Fixture::new(&[("a/Cargo.toml", &manifest)]);
    let packages = fixture.packages("a/Cargo.toml");
    assert_eq!(packages[0].rustversion_crates, ["rustversion_compat"]);
}

#[test]
fn trusts_only_the_real_workspace_crates_of_std() {
    let manifest = package(
        "a",
        r#"
        [dependencies]
        core = { package = "rustc-std-workspace-core", path = "../core" }
        alloc = { package = "rustc-std-workspace-poly", path = "../poly" }
        "#,
    );
    let fixture = Fixture::new(&[("a/Cargo.toml", &manifest)]);
    let packages = fixture.packages("a/Cargo.toml");
    assert_eq!(packages[0].renamed_crates, ["alloc"]);
}

#[test]
fn reports_path_dependency_rust_version() {
    let fixture = Fixture::new(&[
        (
            "a/Cargo.toml",
            &package(
                "a",
                "[dependencies]\ndep = { path = \"../dep\" }\n[build-dependencies]\nbuild = { path = \"../build\" }",
            ),
        ),
        (
            "dep/Cargo.toml",
            &external("dep", "rust-version = \"1.70\"\n[dependencies]\ndeep = { path = \"../deep\" }"),
        ),
        ("deep/Cargo.toml", &external("deep", "rust-version = \"1.71.1\"")),
        ("build/Cargo.toml", &external("build", "rust-version = \"1.72\"")),
    ])
    .lock("a/Cargo.toml");
    let project = fixture.load("a/Cargo.toml");
    assert_labels(
        &project,
        &[
            ("dependency dep 0.1.0", "1.70.0"),
            ("dependency deep 0.1.0 (from dep)", "1.71.1"),
            ("dependency build 0.1.0", "1.72.0"),
        ],
    );
    for finding in &project.findings {
        assert_eq!(finding.location.file, project.root.join("Cargo.toml"));
    }
    assert!(project.warnings.is_empty(), "{:?}", project.warnings);
}

#[test]
fn skips_dev_dependency() {
    let fixture = Fixture::new(&[
        (
            "a/Cargo.toml",
            &package(
                "a",
                r#"
                [dev-dependencies]
                dev = { path = "../dev" }
                [dependencies]
                optional = { path = "../optional", optional = true }
                [target.wasm32-unknown-unknown.dependencies]
                platform = { path = "../platform" }
                "#,
            ),
        ),
        (
            "dev/Cargo.toml",
            &external("dev", "rust-version = \"1.70\""),
        ),
        (
            "optional/Cargo.toml",
            &external("optional", "rust-version = \"1.70\""),
        ),
        (
            "platform/Cargo.toml",
            &external("platform", "rust-version = \"1.70\""),
        ),
    ])
    .lock("a/Cargo.toml");
    let project = fixture.load("a/Cargo.toml");
    assert_labels(&project, &[]);
    assert!(project.warnings.is_empty(), "{:?}", project.warnings);
}

/// `cargo metadata` merges the features that every member and every
/// dev-dependency asks for. A normal build of `a` does not use `extra`.
#[test]
fn skips_dependency_of_unused_feature() {
    let a = package(
        "a",
        "edition = \"2021\"\n[dependencies]\ndep = { path = \"../../dep\" }\n\
         [dev-dependencies]\ndep = { path = \"../../dep\", features = [\"f\"] }",
    );
    let b = package(
        "b",
        "[dependencies]\ndep = { path = \"../../dep\", features = [\"f\"] }",
    );
    let fixture = Fixture::new(&[
        (
            "ws/Cargo.toml",
            "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"2\"",
        ),
        ("ws/a/Cargo.toml", &a),
        ("ws/b/Cargo.toml", &b),
        (
            "dep/Cargo.toml",
            &external(
                "dep",
                "[features]\nf = [\"extra\"]\n[dependencies]\nextra = { path = \"../extra\", optional = true }",
            ),
        ),
        ("extra/Cargo.toml", &external("extra", "rust-version = \"1.90\"")),
    ])
    .lock("ws/Cargo.toml");
    assert_labels(
        &fixture.load("ws/a/Cargo.toml"),
        &[("edition 2021", "1.56.0")],
    );
    assert_labels(
        &fixture.load("ws/b/Cargo.toml"),
        &[("dependency extra 0.1.0 (from dep)", "1.90.0")],
    );
}

#[test]
fn ignores_rust_version_of_workspace_members() {
    let fixture = Fixture::new(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"2\"",
        ),
        (
            "a/Cargo.toml",
            &package(
                "a",
                "rust-version = \"1.90\"\n[dependencies]\nb = { path = \"../b\" }",
            ),
        ),
        ("b/Cargo.toml", &package("b", "rust-version = \"1.90\"")),
    ])
    .lock("Cargo.toml");
    assert_labels(&fixture.load("Cargo.toml"), &[]);
    assert_labels(&fixture.load("a/Cargo.toml"), &[]);
}

const DEPENDENT: &str = "edition = \"2021\"\n[dependencies]\ndep = { path = \"../dep\" }";

#[test]
fn reads_dependencies_without_lockfile_and_creates_none() {
    let fixture = Fixture::new(&[
        ("a/Cargo.toml", &package("a", DEPENDENT)),
        (
            "dep/Cargo.toml",
            &external("dep", "rust-version = \"1.70\""),
        ),
    ]);
    let project = fixture.load("a/Cargo.toml");
    assert_labels(
        &project,
        &[
            ("edition 2021", "1.56.0"),
            ("dependency dep 0.1.0", "1.70.0"),
        ],
    );
    assert!(project.warnings.is_empty(), "{:?}", project.warnings);
    assert!(!fixture.path("a/Cargo.lock").exists());
}

#[test]
fn ignores_stale_lockfile() {
    let fixture = Fixture::new(&[
        ("a/Cargo.toml", &package("a", "edition = \"2021\"")),
        (
            "dep/Cargo.toml",
            &external("dep", "rust-version = \"1.70\""),
        ),
    ])
    .lock("a/Cargo.toml");
    fixture.write("a/Cargo.toml", &package("a", DEPENDENT));
    let project = fixture.load("a/Cargo.toml");
    assert_labels(
        &project,
        &[
            ("edition 2021", "1.56.0"),
            ("dependency dep 0.1.0", "1.70.0"),
        ],
    );
    assert!(project.warnings.is_empty(), "{:?}", project.warnings);
}

#[test]
fn analyzes_all_virtual_workspace_members() {
    let fixture = Fixture::new(&[
        (
            "ws/Cargo.toml",
            "[workspace]\nmembers = [\"a\", \"b\"]\ndefault-members = [\"a\"]\nresolver = \"2\"\n\
             [workspace.package]\nedition = \"2024\"",
        ),
        ("ws/a/Cargo.toml", &package("a", "edition = \"2021\"")),
        (
            "ws/b/Cargo.toml",
            &package(
                "b",
                "edition.workspace = true\n[dependencies]\ndep = { path = \"../../dep\" }",
            ),
        ),
        (
            "dep/Cargo.toml",
            &external("dep", "rust-version = \"1.70\""),
        ),
    ])
    .lock("ws/Cargo.toml");
    let all = fixture.load("ws/Cargo.toml");
    assert_labels(
        &all,
        &[
            ("edition 2021", "1.56.0"),
            ("edition 2024", "1.85.0"),
            ("dependency dep 0.1.0", "1.70.0"),
        ],
    );
    assert_eq!(all.packages.len(), 2);

    let one = fixture.load("ws/a/Cargo.toml");
    assert_labels(&one, &[("edition 2021", "1.56.0")]);
    assert_eq!(one.packages.len(), 1);
}

/// Without a package, Cargo would select the default members.
#[test]
fn ignores_default_members_for_a_single_package() {
    let fixture = Fixture::new(&[
        (
            "ws/Cargo.toml",
            &package(
                "root",
                "[dependencies]\nold = { path = \"../old\" }\n\
                 [workspace]\nmembers = [\"b\"]\ndefault-members = [\"b\"]",
            ),
        ),
        (
            "ws/b/Cargo.toml",
            &package("b", "[dependencies]\nnew = { path = \"../../new\" }"),
        ),
        (
            "old/Cargo.toml",
            &external("old", "rust-version = \"1.60\""),
        ),
        (
            "new/Cargo.toml",
            &external("new", "rust-version = \"1.90\""),
        ),
    ])
    .lock("ws/Cargo.toml");
    for relax in [false, true] {
        let root = fixture.load_with("ws/Cargo.toml", relax);
        assert_labels(&root, &[("dependency old 0.1.0", "1.60.0")]);
        let member = fixture.load_with("ws/b/Cargo.toml", relax);
        assert_labels(&member, &[("dependency new 0.1.0", "1.90.0")]);
    }
}

#[test]
fn errors_on_missing_manifest() {
    let fixture = Fixture::new(&[]);
    assert!(Project::load(Some(&fixture.path("Cargo.toml")), true).is_err());
}

#[test]
fn lists_members_with_their_rust_version() {
    let fixture = Fixture::new(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\nresolver = \"2\"\n\
             [workspace.package]\nrust-version = \"1.70\"",
        ),
        ("a/Cargo.toml", &package("a", "rust-version = \"1.60\"")),
        (
            "b/Cargo.toml",
            &package("b", "rust-version.workspace = true"),
        ),
        ("c/Cargo.toml", &package("c", "")),
    ]);
    let list = |manifest: &str| -> Vec<(String, Option<Version>)> {
        let members = fixture.project(manifest).members();
        let mut list: Vec<_> = members
            .into_iter()
            .map(|member| (member.name, member.rust_version))
            .collect();
        list.sort();
        list
    };
    let a = ("a".to_string(), Some(Version::new(1, 60, 0)));
    let b = ("b".to_string(), Some(Version::new(1, 70, 0)));
    assert_eq!(list("Cargo.toml"), [a.clone(), b, ("c".to_string(), None)]);
    assert_eq!(list("a/Cargo.toml"), [a]);
}

#[test]
fn removes_lock_messages_from_errors() {
    let stderr = "    Updating crates.io index\n    \
        Blocking waiting for file lock on package cache\nerror: a\n  b\n";
    assert_eq!(
        without_lock_messages(stderr),
        "    Updating crates.io index\nerror: a\n  b\n"
    );
    // With `CARGO_TERM_COLOR=always`, which is common in CI.
    let stderr = "\x1b[1m\x1b[92m    Blocking\x1b[0m waiting for file lock on package cache\n\
        \x1b[1m\x1b[91merror\x1b[0m: a\n";
    assert_eq!(
        without_lock_messages(stderr),
        "\x1b[1m\x1b[91merror\x1b[0m: a\n"
    );
}
