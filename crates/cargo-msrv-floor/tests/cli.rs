use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

/// Runs the tool like Cargo does for `cargo msrv-floor`.
fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-msrv-floor"));
    command.arg("msrv-floor").args(args).current_dir(dir);
    command
}

fn run(dir: &Path, args: &[&str]) -> Output {
    command(dir, args).output().unwrap()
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

fn stderr(output: &Output) -> &str {
    std::str::from_utf8(&output.stderr).unwrap()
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
fn cli_exits_with_2_for_missing_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("Cargo.toml");
    let output = run(dir.path(), &["--manifest-path", manifest.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(stderr(&output).starts_with("error: "), "{output:?}");
}

#[test]
fn cli_exits_with_2_for_unknown_option() {
    let output = run(Path::new("."), &["--nope"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn cli_exits_with_2_for_closed_pipe() {
    let dir = project("2021", "");
    let mut child = command(dir.path(), &[])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = stderr(&output);
    assert!(stderr.contains("could not write"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn cli_does_not_panic_without_stderr() {
    // The lockfile is missing, which gives a warning.
    let dir = project_with_dependency();
    for (args, code) in [(&[][..], 0), (&["--check"], 2)] {
        let mut child = command(dir.path(), args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stderr.take());
        assert_eq!(child.wait().unwrap().code(), Some(code), "{args:?}");
    }
}

#[test]
fn cli_help_starts_with_project_description() {
    let description = env!("CARGO_PKG_DESCRIPTION");
    let output = run(Path::new("."), &["--help"]);
    assert!(output.status.success());
    assert_eq!(stdout(&output).lines().next(), Some(description));
}

/// A project with a dependency that needs 1.70, without a lockfile.
fn project_with_dependency() -> TempDir {
    let dir = project("2021", "");
    let write = |path: &str, content: &str| {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    };
    write(
        "Cargo.toml",
        "[package]\nname = \"a\"\nedition = \"2021\"\n[dependencies]\ndep = { path = \"dep\" }",
    );
    write(
        "dep/Cargo.toml",
        "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nrust-version = \"1.70\"\n[workspace]",
    );
    write("dep/src/lib.rs", "");
    dir
}

fn lock(dir: &Path) {
    let status = Command::new(env!("CARGO"))
        .args(["generate-lockfile", "--offline", "--quiet"])
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn cli_ignores_dependencies_with_no_deps() {
    let dir = project_with_dependency();
    let output = run(dir.path(), &["--no-deps"]);
    assert!(stdout(&output).starts_with("floor: >= 1.56 "), "{output:?}");
    assert_eq!(stderr(&output), "");

    lock(dir.path());
    let with = run(dir.path(), &[]);
    assert!(stdout(&with).starts_with("floor: >= 1.70 "), "{with:?}");
    let without = run(dir.path(), &["--no-deps"]);
    assert!(
        stdout(&without).starts_with("floor: >= 1.56 "),
        "{without:?}"
    );
}

#[test]
fn cli_rejects_no_deps_with_relax_deps() {
    let output = run(Path::new("."), &["--no-deps", "--relax-deps"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("cannot be used with"),
        "{output:?}"
    );
}

#[test]
fn cli_prints_only_the_floor() {
    let dir = project_with_dependency();
    for option in ["--output-format", "--format"] {
        let output = run(dir.path(), &[option, "minimal"]);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(stdout(&output), "1.56.0\n");
        // The lockfile is missing.
        assert!(stderr(&output).starts_with("warning: "), "{output:?}");
    }
}

const LET_ELSE: &str = "pub fn f(x: Option<u8>) { let Some(_) = x else { return }; }";

/// Writes a virtual workspace. Each member has a name, more lines for its
/// manifest, and the source of its library.
fn workspace(members: &[(&str, &str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let names: Vec<&str> = members.iter().map(|(name, ..)| *name).collect();
    let root = format!("[workspace]\nresolver = \"2\"\nmembers = {names:?}");
    fs::write(dir.path().join("Cargo.toml"), root).unwrap();
    for (name, rest, lib) in members {
        let member = dir.path().join(name);
        fs::create_dir_all(member.join("src")).unwrap();
        let manifest = format!("[package]\nname = \"{name}\"\nedition = \"2021\"\n{rest}");
        fs::write(member.join("Cargo.toml"), manifest).unwrap();
        fs::write(member.join("src/lib.rs"), lib).unwrap();
    }
    dir
}

#[test]
fn cli_check_sets_the_exit_code() {
    for (declared, code) in [("1.65", 0), ("1.60", 1)] {
        let rest = format!("rust-version = \"{declared}\"");
        let dir = workspace(&[("a", &rest, LET_ELSE)]);
        let output = run(&dir.path().join("a"), &["--check"]);
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert!(stdout(&output).starts_with("a: "), "{output:?}");
        assert_eq!(stderr(&output), "");
    }
}

#[test]
fn cli_check_compares_every_member_with_its_own_floor() {
    let check = |b: &str| {
        let b = format!("rust-version = \"{b}\"");
        let dir = workspace(&[
            ("a", "rust-version = \"1.60\"", ""),
            ("b", &b, LET_ELSE),
            ("c", "", LET_ELSE),
        ]);
        let output = run(dir.path(), &["--check"]);
        (output.status.code(), stdout(&output).to_string())
    };
    assert_eq!(
        check("1.60"),
        (
            Some(1),
            "a: ok (rust-version 1.60, floor 1.56)\n\n\
             b: rust-version 1.60 is below the floor 1.65\n\n\
             1.65  let-else  b/src/lib.rs:1\n\n\
             c: skipped (no rust-version)\n"
                .to_string()
        )
    );
    assert_eq!(check("1.65").0, Some(0));
}

#[test]
fn cli_check_needs_a_rust_version() {
    let output = run(project("2021", "").path(), &["--check"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert_eq!(
        stderr(&output),
        "error: no package declares a rust-version\n"
    );
}

#[test]
fn cli_check_prints_a_warning_once() {
    let rest = "rust-version = \"1.60\"\n[dependencies]\nserde = \"1\"";
    let dir = workspace(&[("a", rest, ""), ("b", rest, "")]);
    let output = run(dir.path(), &["--check"]);
    assert!(output.status.success(), "{output:?}");
    // The lockfile is missing.
    assert_eq!(stderr(&output).matches("warning: ").count(), 1);
}

#[test]
fn cli_rejects_check_with_output_format() {
    let output = run(Path::new("."), &["--check", "--format", "minimal"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("cannot be used with"),
        "{output:?}"
    );
}

#[test]
fn cli_check_keeps_features_of_members_apart() {
    // Outside of the workspace, because members are no evidence.
    let external = tempfile::tempdir().unwrap();
    let package = |name: &str, rest: &str| {
        let dir = external.path().join(name);
        fs::create_dir_all(dir.join("src")).unwrap();
        let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{rest}");
        fs::write(dir.join("Cargo.toml"), manifest).unwrap();
        fs::write(dir.join("src/lib.rs"), "").unwrap();
    };
    package("new", "rust-version = \"1.80\"");
    package(
        "dep",
        "[dependencies]\nnew = { path = \"../new\", optional = true }\n[features]\nx = [\"new\"]",
    );
    let member = |features: &str| {
        let path = external.path().join("dep");
        format!(
            "rust-version = \"1.60\"\n[dependencies]\n\
             dep = {{ path = '{}', features = [{features}] }}",
            path.display()
        )
    };
    let dir = workspace(&[("a", &member(""), ""), ("b", &member("\"x\""), "")]);
    lock(dir.path());
    let output = run(dir.path(), &["--check"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(stderr(&output), "");
    let stdout = stdout(&output);
    assert!(
        stdout.starts_with(
            "a: ok (rust-version 1.60, floor 1.56)\n\n\
             b: rust-version 1.60 is below the floor 1.80\n"
        ),
        "{stdout}"
    );
}

#[test]
fn cli_check_keeps_the_order_of_members() {
    let names = ["a", "b", "c", "d", "e", "f"];
    let members = names.map(|name| (name, "rust-version = \"1.60\"", "mod missing;"));
    let dir = workspace(&members);
    // The first member takes the longest.
    let mut modules = String::from("mod missing;\n");
    for index in 0..300 {
        modules += &format!("mod m{index};\n");
        let module = "pub fn f(x: u8) -> u8 { x }\n".repeat(20);
        fs::write(dir.path().join(format!("a/src/m{index}.rs")), module).unwrap();
    }
    fs::write(dir.path().join("a/src/lib.rs"), modules).unwrap();

    let output = run(dir.path(), &["--check"]);
    assert!(output.status.success(), "{output:?}");
    let expected = names.map(|name| format!("{name}: ok (rust-version 1.60, floor 1.56)\n"));
    assert_eq!(stdout(&output), expected.concat());
    let warnings: Vec<&str> = stderr(&output).lines().collect();
    assert_eq!(warnings.len(), names.len(), "{warnings:?}");
    for (name, warning) in names.iter().zip(warnings) {
        let file = Path::new(name).join("src").join("lib.rs");
        assert!(warning.contains(file.to_str().unwrap()), "{warning}");
    }
}

#[test]
fn cli_needs_no_rustc_without_dependencies() {
    let plain = project("2021", "");
    let ignored = project_with_dependency();
    for (dir, args) in [(&plain, &[][..]), (&ignored, &["--no-deps"])] {
        let output = command(dir.path(), args)
            .env("RUSTC", dir.path().join("missing"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(stderr(&output), "", "{args:?}");
    }
}

#[test]
fn cli_reports_a_stale_lockfile_cleanly() {
    let dir = project_with_dependency();
    lock(dir.path());
    let manifest = dir.path().join("dep/Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(manifest, text.replace("0.1.0", "0.2.0")).unwrap();
    // Whether one call of Cargo waits for another differs from run to run.
    for color in ["never", "always"].repeat(4) {
        let output = command(dir.path(), &[])
            .env("CARGO_TERM_COLOR", color)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let stderr = stderr(&output);
        assert_eq!(stderr.matches("warning: ").count(), 1, "{stderr}");
        let start = "warning: skipped dependencies, try --relax-deps: `cargo metadata` exited";
        assert!(stderr.starts_with(start), "{stderr}");
        assert!(stderr.contains("--locked"), "{stderr}");
        assert!(!stderr.contains("Blocking"), "{stderr}");
    }
}
