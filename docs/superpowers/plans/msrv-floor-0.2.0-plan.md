# msrv-floor 0.2.0 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 스크립트와 CI에서 쓰기 좋게 `--no-deps`, `--output-format minimal`, `--check`를 넣고 종료 코드를 유닉스 관례에 맞춘다.

**Architecture:** 라이브러리는 의존성을 어떻게 볼지(`Dependencies`)와 분석할 패키지 목록(`members`)만 새로 내보낸다. `--check`는 멤버마다 기존 `analyze`를 부르고 바이너리에서 비교한다. 출력 코드는 `main.rs`에서 `report.rs`로 옮긴다.

**Tech Stack:** 기존 그대로. 새 의존성은 없다.

**Spec:** `docs/superpowers/specs/msrv-floor-design.md` (5절의 `--no-deps`, 6절)

## Global Constraints

- 실제 필요 버전보다 높은 하한을 내지 않는다. 분석 대상 프로젝트의 파일을 수정하지 않는다.
- 종료 코드: 0 성공, 1 `--check` 실패, 2 오류.
- 결과는 stdout, 경고와 오류는 stderr.
- 옵션을 주지 않았을 때의 리포트는 한 글자도 바뀌지 않는다.
- 도구의 `rust-version`은 1.85로 둔다.
- 코드, 주석, CLI 문구, 커밋 메시지는 영어. 커밋은 Conventional Commits.
- push, 태그, 배포는 imagi가 한다.

## Review Focus

1. 멤버마다 선언한 버전이 다른 virtual workspace: 다른 멤버의 하한 때문에 실패하지 않는다 (Task 4).
2. 선언한 버전과 하한이 같음(`1.65`와 `1.65.0`): 통과한다 (Task 4).
3. `rust-version.workspace = true`: 상속한 값으로 비교한다 (Task 4).
4. 읽는 쪽이 먼저 닫힌 파이프: 패닉하지 않고 2로 끝난다 (Task 1).
5. `Cargo.lock`이 없는 프로젝트의 `minimal`: 경고가 나와도 stdout은 한 줄이다 (Task 3).

## Plan Rulings

설계 문서에 없어 계획에서 정한 것:

- 멤버별로 `analyze`를 부르면 같은 경고가 반복될 수 있으므로, 같은 문구는 한 번만 출력한다.
- `--check`의 출력에는 `skipped: N cfg-gated items`를 넣지 않는다.
- `analyze`의 `relax_deps: bool`을 `Dependencies`로 바꾼다. 공개 API가 깨지지만 0.2.0이므로 괜찮다.

## File Structure

```text
crates/cargo-msrv-floor/src/
  main.rs      CLI options, exit codes, writing to stdout
  report.rs    NEW: text of the report, the minimal output and the check
  lib.rs       Dependencies, analyze()
  project.rs   members()
crates/cargo-msrv-floor/tests/cli.rs    options, exit codes, stdout and stderr
README.md, CHANGELOG.md, Cargo.toml, Cargo.lock
```

---

### Task 1: Exit codes and report module

**Files:** Create `src/report.rs`; modify `src/main.rs`; test `tests/cli.rs`

**Interfaces — Produces:**

```rust
// report.rs
pub fn render(analysis: &Analysis, table_rust: &Version, top: usize, relax_deps: bool) -> String;
// main.rs
fn main() -> ExitCode;                       // prints `error: {error:#}` and returns 2 on Err
fn run(args: &Args) -> anyhow::Result<ExitCode>;
```

- [ ] **Step 1:** `render`부터 `short`까지와 그 단위 테스트를 `report.rs`로 그대로 옮긴다. `cli_defaults_top_to_ten`은 `main.rs`에 남긴다.
- [ ] **Step 2:** `cargo test -p cargo-msrv-floor --bins` → PASS. commit `"refactor: move the report to its own module"`
- [ ] **Step 3: Write the failing tests** (`cli.rs`)

```rust
// Rename cli_exits_nonzero_for_missing_manifest.
fn cli_exits_with_2_for_missing_manifest()
    // code() == Some(2), stdout is empty, stderr starts with "error: "
fn cli_exits_with_2_for_unknown_option()     // --nope
fn cli_exits_with_2_for_closed_pipe()
    // spawn with piped stdout and stderr, drop child.stdout at once, then wait
    // code() == Some(2), stderr contains "could not write" and not "panicked"
```

- [ ] **Step 4:** `cargo test -p cargo-msrv-floor --test cli` → 첫째와 셋째가 FAIL (1, 101)
- [ ] **Step 5:** 구현한다. `print!` 대신 stdout에 `write_all`과 `flush`를 하고, 실패하면 `could not write the output`을 context로 붙인다.
- [ ] **Step 6:** 같은 명령 → PASS. commit `"feat!: exit with 2 on errors"`

### Task 2: `--no-deps`

**Files:** Modify `src/lib.rs`, `src/main.rs`; test `tests/cli.rs`

**Interfaces — Produces:**

```rust
// lib.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dependencies {
    /// Leave them out.
    Ignored,
    /// Use the versions in `Cargo.lock`.
    Locked,
    /// Look for older versions than those in `Cargo.lock`.
    Relaxed,
}
pub fn analyze(manifest_path: Option<&Path>, dependencies: Dependencies, table: &Table)
    -> anyhow::Result<Analysis>;
```

- [ ] **Step 1: Write the failing tests** (`cli.rs`). 픽스처는 edition 2021 패키지가 workspace 밖의 경로 의존성(`rust-version = "1.70"`)을 쓰는 것이다.

```rust
fn cli_ignores_dependencies_with_no_deps()
    // with a lockfile: "floor: >= 1.70" without the option, "floor: >= 1.56" with it
    // without a lockfile: stderr is empty with the option
fn cli_rejects_no_deps_with_relax_deps()     // code 2
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor --test cli deps` → FAIL
- [ ] **Step 3:** 구현한다. `Ignored`면 `add_dependencies`를 부르지 않는다. 옵션 설명은 `Ignore dependencies and check only the code and edition`이다.
- [ ] **Step 4:** 같은 명령 → PASS. commit `"feat: add --no-deps"`

### Task 3: `--output-format minimal`

**Files:** Modify `src/main.rs`, `src/report.rs`; test `tests/cli.rs`, `src/report.rs`

**Interfaces — Produces:**

```rust
// main.rs; the option has visible_alias = "format"
#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum OutputFormat { Human, Minimal }
// report.rs
pub fn minimal(analysis: &Analysis) -> String;      // "1.80.0\n", or "1.0.0\n" without findings
pub fn is_estimate(analysis: &Analysis) -> bool;    // only relaxed dependencies set the floor
```

`dependency_note`도 `is_estimate`와 같은 판단을 쓴다. 판단이 두 곳에 따로 있으면 안 된다.

- [ ] **Step 1: Write the failing tests**

```rust
// report.rs
fn minimal_prints_three_components()         // 1.80.0 -> "1.80.0\n", 1.71.1 -> "1.71.1\n"
fn minimal_prints_1_0_0_without_requirement()
fn only_relaxed_dependencies_are_an_estimate()
    // true for Cargo.toml; false for Cargo.lock, and when code needs the same version
// cli.rs
fn cli_prints_only_the_floor()
    // for `--output-format minimal` and `--format minimal`, with a dependency and no lockfile:
    // stdout == "1.56.0\n", stderr starts with "warning: ", code 0
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor --bins --test cli` → FAIL
- [ ] **Step 3:** 구현한다. 추정값이면 stderr에 `warning: this is an estimate: other dependency versions may need less`를 쓴다.
- [ ] **Step 4:** 같은 명령 → PASS. commit `"feat: add --output-format minimal"`

### Task 4: `--check`

**Files:** Modify `src/project.rs`, `src/lib.rs`(re-export), `src/main.rs`, `src/report.rs`; test `tests/{project,cli}.rs`, `src/report.rs`

**Interfaces — Produces:**

```rust
// project.rs
pub struct Member { pub name: String, pub manifest: PathBuf, pub rust_version: Option<Version> }
/// Lists the package of `manifest_path`, or every member if it is a virtual workspace.
pub fn members(manifest_path: Option<&Path>) -> anyhow::Result<Vec<Member>>;
// report.rs
pub struct Check { pub text: String, pub passed: bool }
pub fn check(name: &str, declared: &Version, analysis: &Analysis, top: usize, relax_deps: bool)
    -> Check;
```

`members`와 `load`는 패키지를 고르는 코드를 함께 쓴다.

- [ ] **Step 1: Write the failing tests**

```rust
// project.rs
fn lists_members_with_their_rust_version()
    // virtual workspace: a declares 1.60, b inherits 1.70 from the workspace, c declares none
    // the manifest of a alone lists only a
// report.rs
fn check_passes_at_the_same_version()
    // declared 1.65.0, floor 1.65.0: "a: ok (rust-version 1.65, floor 1.65)\n"
fn check_passes_without_requirement()
    // "a: ok (rust-version 1.65, no requirement found)\n"
fn check_shows_only_newer_requirements()
    // declared 1.65.0, findings 1.80, 1.65, 1.56: the first line is
    // "a: rust-version 1.65 is below the floor 1.80", and only the 1.80 row follows
fn check_explains_floor_set_by_dependencies()  // same note as the report
// cli.rs
fn cli_check_sets_the_exit_code()
    // let-else with rust-version 1.65: code 0. With 1.60: code 1, output on stdout
fn cli_check_compares_every_member_with_its_own_floor()
    // virtual workspace: a declares 1.60 and needs 1.56, b declares 1.60 and needs 1.65,
    // c declares none. a is ok, b fails, "c: skipped (no rust-version)", code 1
    // with b at 1.65: code 0
fn cli_check_needs_a_rust_version()          // code 2, "error: no package declares a rust-version"
fn cli_check_prints_a_warning_once()         // two members with a dependency, no lockfile
fn cli_rejects_check_with_output_format()    // code 2
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor --bins --test cli --test project` → FAIL
- [ ] **Step 3:** 구현한다. 여러 줄인 결과는 앞뒤 패키지와 빈 줄로 나눈다. 옵션 설명은 `Fail if the declared rust-version is below the floor`이다.
- [ ] **Step 4:** 같은 명령 → PASS. commit `"feat: add --check"`

### Task 5: Documents and version

**Files:** Modify `README.md`, `CHANGELOG.md`, `crates/cargo-msrv-floor/Cargo.toml`, `Cargo.lock`, 설계 문서의 상태 줄

- [ ] **Step 1:** `README.md`에 새 옵션, 종료 코드 표, CI에서 `--check` 쓰는 법, 아래 cargo-msrv 예시를 넣는다. `--ignore-rust-version`이 없으면 선언한 `rust-version`보다 낮은 툴체인을 Cargo가 거부한다는 것도 적는다. 이 예시는 cargo-msrv 0.19.6으로 확인했다.

```sh
v=$(cargo msrv-floor --format minimal)
cargo msrv verify --rust-version "$v" -- cargo check --ignore-rust-version ||
  cargo msrv find --min "$v" -- cargo check --ignore-rust-version
```

- [ ] **Step 2:** 버전을 `0.2.0`으로 올리고 `CHANGELOG.md`에 `## 0.2.0 (날짜)`를 쓴다. 오류의 종료 코드가 1에서 2로 바뀐 것과 `analyze`의 인자가 바뀐 것을 맨 앞에 둔다.
- [ ] **Step 3:** `cargo test --locked`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo fmt --check` → 모두 통과
- [ ] **Step 4:** 이 저장소에서 `cargo run -p cargo-msrv-floor -- msrv-floor --check`, axum-core 0.4.5에서 `--check --no-deps`를 돌린다. 앞은 `cargo-msrv-floor`가 ok이고, 뒤는 1.57이 1.65보다 낮다며 1로 끝나야 한다.
- [ ] **Step 5:** commit `"docs: describe --check, --no-deps and minimal output"`, `"chore: prepare 0.2.0"`
