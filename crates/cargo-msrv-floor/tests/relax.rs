use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;

/// A project next to a replacement for crates.io, so that nothing is downloaded.
struct Fixture(TempDir);

impl Fixture {
    /// `registry` lists the name, version, `rust-version` and dependencies of
    /// each package. The `rust-version` can be empty.
    fn new(files: &[(&str, &str)], registry: &[(&str, &str, &str, &str)]) -> Self {
        let fixture = Fixture(tempfile::tempdir().unwrap());
        fixture.write(
            ".cargo/config.toml",
            "[source.crates-io]\nreplace-with = \"local\"\n[source.local]\ndirectory = \"registry\"",
        );
        fs::create_dir(fixture.path("registry")).unwrap();
        for (name, version, rust_version, dependencies) in registry {
            let dir = format!("registry/{name}-{version}");
            let rust_version = match *rust_version {
                "" => String::new(),
                version => format!("rust-version = \"{version}\"\n"),
            };
            fixture.write(
                &format!("{dir}/Cargo.toml"),
                &format!(
                    "[package]\nname = \"{name}\"\nversion = \"{version}\"\nedition = \"2021\"\n\
                     {rust_version}[dependencies]\n{dependencies}"
                ),
            );
            fixture.write(
                &format!("{dir}/.cargo-checksum.json"),
                &format!("{{\"files\":{{}},\"package\":\"{:064}\"}}", 0),
            );
        }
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
        let lib = path.with_file_name("src").join("lib.rs");
        if content.contains("[package]") && !lib.exists() {
            fs::create_dir_all(lib.parent().unwrap()).unwrap();
            fs::write(lib, "").unwrap();
        }
    }

    /// Locks the newest versions of the project in `p`.
    fn lock(self) -> Self {
        let output = Command::new(env!("CARGO"))
            .arg("generate-lockfile")
            .env("CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS", "allow")
            .current_dir(self.path("p"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        self
    }

    /// Runs the tool with `--relax-deps`.
    fn relax(&self, dir: &str, env: &[(&str, &Path)]) -> Output {
        self.run(dir, &["--relax-deps"], env)
    }

    /// Runs the tool in `dir`. Checks that it ends, and that no file was created
    /// or changed.
    fn run(&self, dir: &str, args: &[&str], env: &[(&str, &Path)]) -> Output {
        let before = snapshot(self.0.path());
        let mut child = Command::new(env!("CARGO_BIN_EXE_cargo-msrv-floor"))
            .args(["msrv-floor", "--top", "99"])
            .args(args)
            .envs(env.iter().copied())
            .current_dir(self.path(dir))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if start.elapsed() > Duration::from_secs(60) {
                child.kill().unwrap();
                panic!("the tool did not end");
            }
            thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        assert!(before == snapshot(self.0.path()), "files were modified");
        assert!(output.status.success());
        output
    }

    /// Checks the rows of the report and that there is no warning.
    #[track_caller]
    fn assert_rows(&self, dir: &str, expected: &[&str]) {
        let output = self.relax(dir, &[]);
        assert_eq!(String::from_utf8_lossy(&output.stderr), "");
        assert_eq!(rows(&output), expected);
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

/// Returns the rows of the report with single spaces.
fn rows(output: &Output) -> Vec<String> {
    let stdout = std::str::from_utf8(&output.stdout).unwrap();
    let words = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
    let rows = stdout.split_once("\n\n").map_or("", |(_, rows)| rows);
    rows.lines().map(words).collect()
}

fn package(name: &str, rest: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{rest}")
}

/// Every version of `dep` is allowed by `dep = "1"`.
const REGISTRY: &[(&str, &str, &str, &str)] = &[
    ("dep", "1.0.0", "1.60", ""),
    ("dep", "1.1.0", "1.70.1", ""),
    ("dep", "1.2.0", "1.80", ""),
    ("dep", "1.3.0", "1.90", ""),
    ("fixed", "1.0.0", "1.65", ""),
];

/// With a target below 1.65, Cargo finds no version of `fixed` and takes the
/// newest one, which is not a reason to give up on `dep`.
#[test]
fn relaxes_to_the_lowest_possible_version() {
    let manifest = package("p", "[dependencies]\ndep = \"1\"\nfixed = \"1\"");
    let fixture = Fixture::new(&[("p/Cargo.toml", &manifest)], REGISTRY).lock();
    fixture.assert_rows(
        "p",
        &[
            "1.65 dependency fixed 1.0.0 Cargo.toml",
            "1.60 dependency dep 1.0.0 Cargo.toml",
        ],
    );
}

#[test]
fn finds_patch_versions() {
    for (edition, versions, expected) in [
        ("2015", ["1.70.1", "1.71", "1.80"], "1.70.1"),
        ("2015", ["1.70", "1.70.1", "1.80"], "1.70"),
        ("2015", ["1.70.1", "1.70.2", "1.70.3"], "1.70.1"),
        // The search starts at 1.56.0.
        ("2021", ["1.56.1", "1.56.2", "1.90"], "1.56.1"),
    ] {
        let manifest = package(
            "p",
            &format!("edition = \"{edition}\"\n[dependencies]\ndep = \"1\""),
        );
        let registry = [
            ("dep", "1.0.0", versions[0], ""),
            ("dep", "1.1.0", versions[1], ""),
            ("dep", "1.2.0", versions[2], ""),
        ];
        let fixture = Fixture::new(&[("p/Cargo.toml", &manifest)], &registry).lock();
        let rows = rows(&fixture.relax("p", &[]));
        assert_eq!(
            rows[0],
            format!("{expected} dependency dep 1.0.0 Cargo.toml")
        );
    }
}

/// The old version of `a` needs a version of `b` with a `rust-version`, and the
/// new one needs a version without any.
#[test]
fn ends_without_any_requirement() {
    let manifest = |version: &str| {
        let dependencies = format!(
            "[dependencies]\nc = \"1\"\n\
             [target.wasm32-unknown-unknown.dependencies]\na = \"{version}\""
        );
        package("p", &format!("edition = \"2021\"\n{dependencies}"))
    };
    let registry = [
        ("a", "1.0.0", "1.56", "b = \"=1.1.0\""),
        ("a", "1.1.0", "1.60", "b = \"=1.0.0\""),
        ("b", "1.0.0", "", ""),
        ("b", "1.1.0", "1.90", ""),
        ("c", "1.0.0", "", "b = \"1\""),
    ];
    let fixture = Fixture::new(&[("p/Cargo.toml", &manifest("=1.0.0"))], &registry).lock();
    fixture.write("p/Cargo.toml", &manifest("1"));
    let locked = fixture.run("p", &[], &[]);
    assert_eq!(
        rows(&locked)[0],
        "1.90 dependency b 1.1.0 (from c) Cargo.lock"
    );
    fixture.assert_rows("p", &["1.56 edition 2021 Cargo.toml"]);
}

/// Only one package can link to a native library.
#[test]
fn respects_native_libraries() {
    let native = "links = \"native\"\nbuild = \"build.rs\"\n";
    let old = format!(
        "[package]\nname = \"dep\"\nversion = \"1.0.0\"\nrust-version = \"1.60\"\n{native}"
    );
    let manifest = package("p", &format!("{native}[dependencies]\ndep = \"1\""));
    let fixture = Fixture::new(
        &[
            ("p/Cargo.toml", &manifest),
            ("p/build.rs", "fn main() {}"),
            ("registry/dep-1.0.0/Cargo.toml", &old),
            ("registry/dep-1.0.0/build.rs", "fn main() {}"),
        ],
        &[
            ("dep", "1.0.0", "1.60", ""),
            ("dep", "1.1.0", "1.70", ""),
            ("dep", "1.2.0", "1.90", ""),
        ],
    )
    .lock();
    fixture.assert_rows("p", &["1.70 dependency dep 1.1.0 Cargo.toml"]);
}

/// `tests` needs a newer version of `dep` than the package itself does. `both` is
/// also a normal dependency.
#[test]
fn ignores_dev_dependencies() {
    let registry = [
        ("dep", "1.0.0", "1.60", ""),
        ("dep", "1.1.0", "1.90", ""),
        (
            "tests",
            "1.0.0",
            "1.90",
            "dep = \"1.1\"\n[features]\nx = []",
        ),
        ("both", "1.0.0", "1.57", "[features]\nx = []"),
    ];
    let normal = "[dependencies]\ndep = \"1\"\nboth = \"1\"";
    let features = "[features]\ndefault = [\"tests/x\", \"both/x\"]";
    for (dev, workspace) in [
        ("[dev-dependencies]\ntests = \"1\"", ""),
        (
            "[target.'cfg(all())'.dev-dependencies]\ntests = \"1\"\nboth = \"1\"",
            "",
        ),
        (
            "[dev-dependencies]\ntests.workspace = true",
            "[workspace.dependencies]\ntests = \"1\"",
        ),
    ] {
        let manifest = package("p", &[normal, dev, features, workspace].join("\n"));
        let fixture = Fixture::new(&[("p/Cargo.toml", &manifest)], &registry).lock();
        fixture.assert_rows(
            "p",
            &[
                "1.60 dependency dep 1.0.0 Cargo.toml",
                "1.57 dependency both 1.0.0 Cargo.toml",
            ],
        );
    }
}

#[test]
fn respects_version_requirements() {
    let manifest = package("p", "[dependencies]\ndep = \"1.1\"");
    let fixture = Fixture::new(&[("p/Cargo.toml", &manifest)], REGISTRY).lock();
    fixture.assert_rows("p", &["1.70.1 dependency dep 1.1.0 Cargo.toml"]);
}

#[test]
fn relaxes_without_lockfile() {
    let manifest = package("p", "[dependencies]\ndep = \"1\"");
    let fixture = Fixture::new(&[("p/Cargo.toml", &manifest)], REGISTRY);
    fixture.assert_rows("p", &["1.60 dependency dep 1.0.0 Cargo.toml"]);
}

#[test]
fn stops_at_the_floor_of_the_code() {
    let manifest = package("p", "edition = \"2024\"\n[dependencies]\ndep = \"1\"");
    let fixture = Fixture::new(&[("p/Cargo.toml", &manifest)], REGISTRY).lock();
    fixture.assert_rows(
        "p",
        &[
            "1.85 edition 2024 Cargo.toml",
            "1.80 dependency dep 1.2.0 Cargo.toml",
        ],
    );
}

#[test]
fn keeps_lockfile_when_it_is_not_higher() {
    let manifest = package("p", "edition = \"2024\"\n[dependencies]\ndep = \"=1.2\"");
    let fixture = Fixture::new(&[("p/Cargo.toml", &manifest)], REGISTRY).lock();
    fixture.assert_rows(
        "p",
        &[
            "1.85 edition 2024 Cargo.toml",
            "1.80 dependency dep 1.2.0 Cargo.lock",
        ],
    );
}

#[test]
fn falls_back_to_lockfile_with_warning() {
    let manifest = package("p", "[dependencies]\ndep = \"1\"");
    let locked = Fixture::new(&[("p/Cargo.toml", &manifest)], REGISTRY).lock();
    let missing = locked.path("missing");
    let no_temp_dir = ["TMP", "TEMP", "TMPDIR"].map(|name| (name, missing.as_path()));

    let output = locked.relax("p", &no_temp_dir);
    assert_eq!(rows(&output), ["1.90 dependency dep 1.3.0 Cargo.lock"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("warning: used the dependency versions in Cargo.lock"),
        "{stderr}"
    );
    assert_eq!(stderr.matches("warning:").count(), 1, "{stderr}");

    let unlocked = Fixture::new(&[("p/Cargo.toml", &manifest)], REGISTRY);
    let output = unlocked.relax("p", &no_temp_dir);
    assert!(rows(&output).is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("warning: skipped dependencies"),
        "{stderr}"
    );
}

#[test]
fn uses_only_the_lockfile_by_default() {
    let manifest = package("p", "[dependencies]\ndep = \"1\"");
    // A resolution would need a temporary directory.
    let locked = Fixture::new(&[("p/Cargo.toml", &manifest)], REGISTRY).lock();
    let missing = locked.path("missing");
    let no_temp_dir = ["TMP", "TEMP", "TMPDIR"].map(|name| (name, missing.as_path()));
    let output = locked.run("p", &[], &no_temp_dir);
    assert_eq!(rows(&output), ["1.90 dependency dep 1.3.0 Cargo.lock"]);
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");

    let unlocked = Fixture::new(&[("p/Cargo.toml", &manifest)], REGISTRY);
    let output = unlocked.run("p", &[], &[]);
    assert!(rows(&output).is_empty());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "warning: skipped dependencies, try --relax-deps: Cargo.lock not found\n"
    );
}

#[test]
fn explains_a_floor_set_by_dependencies() {
    let notes = |manifest: &str, args: &[&str]| {
        let fixture = Fixture::new(&[("p/Cargo.toml", manifest)], REGISTRY).lock();
        let output = fixture.run("p", args, &[]);
        let stdout = String::from_utf8(output.stdout).unwrap();
        let first = stdout.split("\n\n").next().unwrap().to_string();
        first.lines().skip(1).collect::<Vec<_>>().join("\n")
    };
    let manifest = package("p", "edition = \"2021\"\n[dependencies]\ndep = \"1\"");
    assert_eq!(
        notes(&manifest, &[]),
        "set by dependencies in Cargo.lock; your code needs >= 1.56\n\
         try --relax-deps to look for older dependency versions"
    );
    assert_eq!(
        notes(&manifest, &["--relax-deps"]),
        "set by dependencies; your code needs >= 1.56\n\
         this is an estimate: other dependency versions may need less"
    );
}

/// The manifest does not name an indirect dependency, so the report says which
/// of its dependencies need it.
#[test]
fn shows_where_indirect_dependencies_come_from() {
    let registry = [
        ("deep", "1.0.0", "1.64", ""),
        ("middle", "1.0.0", "1.63", "deep = \"1\""),
        ("one", "1.0.0", "1.62", "middle = \"1\""),
        ("two", "1.0.0", "1.61", "middle = \"1\""),
        ("three", "1.0.0", "1.60", "two = \"1\""),
    ];
    let member = package("member", "[dependencies]\nthree = \"1\"");
    let fixture = Fixture::new(
        &[
            (
                "p/Cargo.toml",
                &package(
                    "p",
                    "[dependencies]\none = \"1\"\nmember = { path = \"member\" }\n[workspace]",
                ),
            ),
            ("p/member/Cargo.toml", &member),
        ],
        &registry,
    )
    .lock();
    fixture.assert_rows(
        "p",
        &[
            "1.64 dependency deep 1.0.0 (from one and 1 other) Cargo.toml",
            "1.63 dependency middle 1.0.0 (from one and 1 other) Cargo.toml",
            "1.62 dependency one 1.0.0 Cargo.toml",
            "1.61 dependency two 1.0.0 (from three) Cargo.toml",
            "1.60 dependency three 1.0.0 Cargo.toml",
        ],
    );
}

/// Cargo also prints warnings and its progress.
#[test]
fn shows_only_the_error_of_cargo() {
    let manifest = package("p", "unknown = 1\n[dependencies]\ndep = \"9\"");
    let fixture = Fixture::new(&[("p/Cargo.toml", &manifest)], REGISTRY);
    let output = fixture.relax("p", &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with(
            "warning: skipped dependencies: Cargo.lock not found; failed to select a version"
        ),
        "{stderr}"
    );
}

#[test]
fn relaxes_every_kind_of_dependency() {
    let names = [
        "shared", "renamed", "build", "host", "enabled", "deep", "macros", "patched", "dev",
        "unused", "wasm", "other",
    ];
    let registry: Vec<_> = names
        .iter()
        .flat_map(|name| [(*name, "1.0.0", "1.60", ""), (*name, "1.1.0", "1.90", "")])
        .collect();
    let member = package(
        "a",
        r#"
        edition.workspace = true
        rust-version.workspace = true
        links = "native"
        build = "build/main.rs"
        [lib]
        path = "source/lib.rs"
        [features]
        default = ["enabled"]
        [dependencies]
        shared.workspace = true
        outside.workspace = true
        member = { path = "../../member" }
        new-name = { package = "renamed", version = "1" }
        enabled = { version = "1", optional = true }
        unused = { version = "1", optional = true }
        patched = "1"
        [build-dependencies]
        build = "1"
        [dev-dependencies]
        dev = "1"
        [target.'cfg(any(unix, windows))'.dependencies]
        host = "1"
        [target.wasm32-unknown-unknown.dependencies]
        wasm = "1"
        "#,
    );
    let fixture = Fixture::new(
        &[
            (
                "p/Cargo.toml",
                r#"
                [workspace]
                members = ["crates/*", "member"]
                resolver = "2"
                [workspace.package]
                edition = "2021"
                rust-version = "1.95"
                [workspace.dependencies]
                shared = "1"
                outside = { path = "../outside" }
                [patch.crates-io]
                patched = { path = "../patched" }
                "#,
            ),
            ("p/crates/a/Cargo.toml", &member),
            ("p/crates/a/build/main.rs", "fn main() {}"),
            ("p/crates/a/source/lib.rs", ""),
            (
                "p/member/Cargo.toml",
                &package(
                    "member",
                    "[lib]\nproc-macro = true\n[dependencies]\nmacros = \"1\"",
                ),
            ),
            (
                "p/crates/other/Cargo.toml",
                &package(
                    "other-member",
                    "edition = \"2024\"\nrust-version = \"1.99\"\n[dependencies]\nother = \"1\"",
                ),
            ),
            (
                "outside/Cargo.toml",
                &format!(
                    "{}\n[workspace]\n",
                    package("outside", "rust-version = \"1.61\"\n[dependencies]\ndeep = \"1\"")
                ),
            ),
            (
                "patched/Cargo.toml",
                "[package]\nname = \"patched\"\nversion = \"1.5.0\"\nrust-version = \"1.62\"\n[workspace]\n",
            ),
        ],
        &registry,
    )
    .lock();
    fixture.assert_rows(
        "p/crates/a",
        &[
            "1.62 dependency patched 1.5.0 crates/a/Cargo.toml",
            "1.61 dependency outside 0.1.0 crates/a/Cargo.toml",
            "1.60 dependency build 1.0.0 and 6 more crates/a/Cargo.toml",
            "1.56 edition 2021 crates/a/Cargo.toml",
        ],
    );
    // The whole workspace, with the edition 2024 of the other member.
    fixture.assert_rows(
        "p",
        &[
            "1.85 edition 2024 crates/other/Cargo.toml",
            "1.62 dependency patched 1.5.0 Cargo.toml",
            "1.61 dependency outside 0.1.0 Cargo.toml",
            "1.60 dependency build 1.0.0 and 7 more Cargo.toml",
            "1.56 edition 2021 crates/a/Cargo.toml",
        ],
    );
}
