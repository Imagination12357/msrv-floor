# msrv-floor 0.3.0 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 결과를 바꾸지 않고 더 빠르고 메모리를 덜 쓰게 만든다.

**Architecture:** 라이브러리를 없애고 CLI 크레이트 하나로 만든다. `Project`가 workspace에 대한 Cargo 조회 결과를 한 번만 구해 멤버끼리 나눠 쓰고, 서로 기다릴 필요 없는 호출은 동시에 한다. 소스는 파일 하나를 검사할 때마다 버리고, 패키지를 다 봐야 아는 조건은 마지막에 적용한다.

**Tech Stack:** 기존 그대로. 스레드는 `std::thread::scope`를 쓴다. `table-gen`에 `semver`와 테스트용 `toml`을 직접 넣는다.

**Spec:** `docs/superpowers/specs/msrv-floor-design.md` (4절, 5절, 8절)

## Global Constraints

- stdout, stderr, 종료 코드는 모든 옵션에서 0.2.0과 같다.
- 실제 필요 버전보다 높은 하한을 내지 않는다. 분석 대상 프로젝트의 파일을 수정하지 않는다.
- 기본 릴리스 프로필은 바꾸지 않는다.
- 도구의 `rust-version`은 1.85로 둔다.
- 코드, 주석, CLI 문구, 커밋 메시지는 영어. 커밋은 Conventional Commits.
- 기준 결과와 측정 스크립트는 저장소 밖에 둔다.
- push, 태그, 배포는 imagi가 한다.

## Review Focus

1. 멤버마다 같은 의존성의 다른 feature를 켜는 workspace: `--check`에서 한 멤버의 하한이 다른 멤버 때문에 오르지 않는다 (Task 2).
2. Cargo를 동시에 불러 잠금을 기다릴 때: `Blocking waiting for file lock`이 경고에 섞이지 않는다 (Task 3).
3. `core`를 가리는 정의가 나중에 읽는 파일에 있음: 먼저 검사한 파일의 근거도 빠진다 (Task 4).
4. 멤버가 여럿인 `--check`: 끝나는 순서와 상관없이 결과와 경고가 멤버 순서대로 나온다 (Task 2).
5. 의존성이 없거나 `--no-deps`인 프로젝트: `rustc`가 없어도 지금처럼 경고 없이 성공한다 (Task 3).

## Plan Rulings

설계 문서에 없어 계획에서 정한 것:

- `cargo tree`는 멤버별로 부른다. 켜지는 feature가 달라서 한 번에 합치면 하한이 높아질 수 있다.
- `--check`는 멤버를 최대 4개씩 동시에 분석한다. 20개 멤버 실험에서 8개씩은 더 빠르지 않았다.
- `cargo metadata`와 동시에 부르는 `cargo tree`에는 `--offline`을 준다. `cargo tree`만 실패하면 `--offline` 없이 다시 부른다. 네트워크가 없을 때 Cargo가 포기하기까지 몇 분이 걸릴 수 있어서, 네트워크를 쓰는 호출이 둘이면 기다리는 시간도 두 배가 되기 때문이다. (구현하면서 바꿈)
- 소스 검사와 잠긴 의존성 조회도 동시에 한다. 잠긴 의존성은 소스의 하한과 상관없기 때문이다. 여러 스레드로 파싱하는 것은 아니다.
- Cargo를 몇 번 부르는지는 자동 테스트로 만들지 않고, 저장소 밖의 감싼 실행 파일로 세어 확인한다.

## File Structure

```text
crates/cargo-msrv-floor/src/
  main.rs         CLI options, exit codes, writing to stdout; declares the modules
  analysis.rs     NEW, from lib.rs: Table, Finding, Location, Analysis, Dependencies, analyze()
  project.rs      Project: what Cargo says about a workspace, looked up once
  relax.rs        search for older dependency versions
  walk.rs         passes each source file on and drops it
  rules.rs        scan(), Assumptions
  report.rs       unchanged, except for its imports
  tests/          NEW, from tests/: mod.rs, analysis.rs, project.rs, rules.rs, walk.rs, toolchains.rs
crates/cargo-msrv-floor/tests/
  cli.rs, relax.rs    run the executable
  samples/            stays here
crates/table-gen/     no longer uses cargo-msrv-floor
```

---

### Task 1: Baseline and CLI-only crate

**Files:** Delete `src/lib.rs`; create `src/analysis.rs`, `src/tests/`; modify every other file in `src/`, `tests/cli.rs`, `crates/table-gen/{Cargo.toml,src/main.rs,tests/gen.rs}`, `.github/workflows/table.yml`, `Cargo.lock`

- [ ] **Step 1: 기준 결과.** `v0.2.0` 태그의 소스를 임시 폴더에 풀어 릴리스로 빌드한다. 실행 파일 두 개를 받아 같은 대상에서 stdout, stderr, 종료 코드를 비교하는 스크립트를 임시 폴더에 만든다. 모두 `CARGO_NET_OFFLINE=true`로 돌린다.
  - `~/.cargo/registry/src`의 모든 크레이트 복사본: 옵션 없이, `--no-deps`
  - 그중 의존성을 오프라인에서 읽을 수 있는 크레이트 50개: `--relax-deps`
  - 이 저장소, 그리고 멤버 20개짜리 복사본 workspace: 옵션 없이, `--no-deps`, `--check`, `--check --no-deps`
- [ ] **Step 2:** 0.2.0끼리 비교한다 → 차이 0개. 차이가 나면 스크립트부터 고친다.
- [ ] **Step 3:** `lib.rs`의 내용을 `analysis.rs`로 옮기고 `main.rs`에서 모듈을 선언한다. `RULES`는 이제 테스트만 쓰므로 `#[cfg(test)]`를 붙인다.
- [ ] **Step 4:** `tests/{project,rules,walk,toolchains}.rs`를 `src/tests/`로 옮긴다. `cli.rs`의 `analyzes_sources_and_metadata`는 `src/tests/analysis.rs`로 옮긴다. 테스트 이름과 단언은 바꾸지 않는다.
- [ ] **Step 5:** `cargo test --locked -p cargo-msrv-floor` → PASS. 옮기기 전과 테스트 개수가 같다. `cargo test -- --ignored`의 툴체인 테스트도 남아 있다.
- [ ] **Step 6: `table-gen`의 실패하는 테스트** (`gen.rs`)

```rust
// Rename lists_new_features_without_rule.
fn lists_new_features()
    // without a table: "async_closure\ndotdoteq_in_patterns\nlet_else\n"
    // with a table that has only dotdoteq_in_patterns: "async_closure\nlet_else\n"
```

- [ ] **Step 7:** `cargo test -p table-gen lists_new_features` → FAIL
- [ ] **Step 8:** `table-gen`에서 `cargo-msrv-floor` 의존성을 뺀다. `Version`은 `semver`에서 가져온다. 예전 표에서는 `name = "..."` 줄만 읽고, `RULES` 조건을 지운다. 테스트의 `Table::parse`는 `gen.rs` 안에서 `toml`로 읽는 작은 도우미로 바꾼다. 표 파일이 없을 때와 있을 때의 동작은 그대로다.
- [ ] **Step 9:** `table.yml`의 문구를 `New language features:`와 `There are no new language features.`로 바꾼다.
- [ ] **Step 10:** `cargo test --locked`, `cargo clippy --locked --all-targets -- -D warnings` → 통과. 기준과 비교 → 차이 0개.
- [ ] **Step 11:** commit `"refactor!: remove the library"`

### Task 2: Look up a workspace once

**Files:** Modify `src/project.rs`, `src/analysis.rs`, `src/main.rs`; test `tests/cli.rs`, `src/tests/{project,analysis}.rs`

**Interfaces — Produces:**

```rust
// project.rs
/// A workspace and what Cargo says about it. `package` is the manifest of a
/// member, or `None` for all of them.
pub struct Project { /* metadata, selected package, and OnceLocks for the host and locked metadata */ }
impl Project {
    pub fn load(manifest_path: Option<&Path>) -> anyhow::Result<Project>;
    pub fn root(&self) -> &Path;
    /// The package that `manifest_path` selects.
    pub fn package(&self) -> Option<&Path>;
    pub fn members(&self) -> Vec<Member>;
    pub fn sources(&self, package: Option<&Path>) -> Vec<SourcePackage>;
    pub fn edition_floors(&self, package: Option<&Path>) -> Vec<Finding>;
    /// Returns the findings and the warnings.
    pub fn dependencies(&self, package: Option<&Path>, floor: Option<&Version>, relax: bool)
        -> (Vec<Finding>, Vec<String>);
}
// analysis.rs
pub fn analyze(project: &Project, package: Option<&Path>, dependencies: Dependencies, table: &Table)
    -> Analysis;
/// Analyzes each member on its own, in the same order.
pub fn analyze_members(project: &Project, members: &[Member], dependencies: Dependencies, table: &Table)
    -> Vec<Analysis>;
```

- `OnceLock`에는 `Result<_, String>`을 넣는다. 오류는 `{error:#}`로 만든 글이라 경고 문구가 그대로다.
- 잠긴 `cargo metadata`는 `Project`가 선택한 manifest로 부른다. 패키지 하나면 지금과 같고, virtual workspace면 루트다.
- `cargo tree`의 `--package`는 `--no-deps` metadata에 있는 패키지 id로 만든다.
- `--check`에서 `rust-version`이 없는 멤버는 지금처럼 분석하지 않는다.

- [ ] **Step 1: Write the tests** (`cli.rs`)

```rust
fn cli_check_keeps_features_of_members_apart()
    // virtual workspace; path dependency `dep` has the optional path dependency `new`
    // (rust-version 1.80) behind feature "x"
    // a: rust-version 1.60, uses dep            -> "a: ok (rust-version 1.60, floor 1.56)"
    // b: rust-version 1.60, uses dep with "x"   -> below the floor 1.80
    // `dep` and `new` are outside of the workspace; locked with lock()
fn cli_check_keeps_the_order_of_members()
    // six members; the first has 300 modules, the others are empty
    // the lines are in the order of the members, and so are their "missing module" warnings
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor --test cli check` → PASS. 지금 동작을 고정하는 테스트라 바꾸기 전에도 통과해야 한다.
- [ ] **Step 3:** `Project`와 `analyze`를 위 모양으로 바꾸고, `src/tests/project.rs`의 도우미를 새 함수에 맞춘다. 단언은 바꾸지 않는다.
- [ ] **Step 4:** `analyze_members`를 `thread::scope`와 작업 스레드 4개(멤버가 적으면 그만큼)로 구현한다. 결과는 멤버 번호 자리에 넣는다.
- [ ] **Step 5:** `cargo test --locked` → PASS. 기준과 비교 → 차이 0개.
- [ ] **Step 6:** 멤버 20개 workspace의 `--check`에서 `CARGO`를 호출을 기록하는 실행 파일로 바꿔 센다 → `metadata` 2번(`--no-deps`, `--locked`), `tree` 20번.
- [ ] **Step 7:** commit `"perf: look up a workspace once for --check"`

### Task 3: Run Cargo calls at the same time

**Files:** Modify `src/project.rs`, `src/relax.rs`, `src/analysis.rs`, `src/main.rs`; test `tests/{cli,relax}.rs`

**Interfaces — Produces:**

```rust
// project.rs
/// `with_host` starts the lookup of the host in the background.
pub fn load(manifest_path: Option<&Path>, with_host: bool) -> anyhow::Result<Project>;
// relax.rs: the package id in the copy, read once with `cargo metadata --no-deps`
pub struct Workspace { /* as before */ package: Option<String> }
```

- `cargo metadata --locked`와 `cargo tree`를 동시에 부른다. `--relax-deps`의 단계도 같은 함수를 쓴다.
- `with_host`는 `--no-deps`가 아닐 때만 `true`다. 호스트를 못 찾은 오류는 의존성을 실제로 읽을 때만 쓴다.
- `analyze`는 잠긴 의존성을 다른 스레드에서 읽는 동안 소스를 검사한다. `--relax-deps`의 탐색은 소스의 하한이 나온 뒤에 시작한다.

- [ ] **Step 1: Write the tests**

```rust
// cli.rs
fn cli_needs_no_rustc_without_dependencies()
    // RUSTC points to a missing file
    // a project without dependencies, and project_with_dependency() with --no-deps:
    // code 0 and an empty stderr
fn cli_reports_a_stale_lockfile_cleanly()
    // project_with_dependency(), locked, then the version of dep changes to 0.2.0
    // one warning that starts with "warning: skipped dependencies, try --relax-deps: "
    // it does not contain "Blocking"
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor --test cli cli_` → PASS. 이것도 지금 동작을 고정한다.
- [ ] **Step 3:** 구현한다.
- [ ] **Step 4:** `cargo test --locked` → PASS. 기준과 비교 → 차이 0개. 오프라인에서 실패하는 크레이트가 많아서 오류 문구도 여기서 확인된다.
- [ ] **Step 5:** commit `"perf: run independent Cargo calls at the same time"`

### Task 4: Drop each file after its scan

**Files:** Modify `src/walk.rs`, `src/rules.rs`, `src/analysis.rs`; test `src/tests/{walk,rules}.rs`

**Interfaces — Produces:**

```rust
// walk.rs
/// Names among `std`, `core` and `alloc` that may refer to something else.
pub struct HiddenCrates { pub renamed: Vec<String>, pub glob: Vec<String> }
pub struct Skipped { pub cfg: usize, pub warnings: Vec<String> }
/// Passes every source file of `package` to `on_file` and returns the names
/// that are known only after the last one. `seen` is shared between packages.
pub fn walk(
    package: &SourcePackage,
    seen: &mut HashSet<PathBuf>,
    skipped: &mut Skipped,
    on_file: impl FnMut(SourceFile),
) -> HiddenCrates;
// SourceFile loses `renamed_crates` and `glob_crates`.

// rules.rs
/// The names that a finding takes for the real standard library crates.
#[derive(Clone, Copy, Default)]
pub struct Assumptions { /* one bit per crate for "not renamed" and for "not behind a glob" */ }
impl Assumptions { pub fn hold(self, hidden: &HiddenCrates) -> bool; }
pub fn scan(file: &SourceFile, table: &Table) -> Vec<(Finding, Assumptions)>;
```

`scan`은 어떤 이름도 가려지지 않았다고 보고 검사하면서, 이름을 푸는 동안 `is_std_crate`와 glob 조건에 물어본 것을 `Assumptions`에 적는다. 지금 코드에서 이 조건이 하나라도 거짓이면 그 경로의 결과는 항상 `None`이다. 그래서 마지막에 `hold`가 거짓인 근거를 빼는 것과 결과가 같다. 문법 기능의 근거에는 가정이 없다.

- [ ] **Step 1: Write the failing tests**

```rust
// rules.rs
fn drops_findings_when_a_later_file_hides_the_name()
    // lib.rs: "mod a; use a::*; type T = core::error::Error;"  a.rs: "pub mod core {}"
    //   -> no finding
    // the same with a.rs: "pub mod other {}" -> core::error::Error on line 1
    // lib.rs "type T = core::error::Error;", then build.rs as a second target with
    //   "extern crate other as core;" -> no finding
fn records_only_the_assumptions_of_a_path()
    // "type T = (std::sync::LazyLock, core::error::Error);" with `core` hidden
    //   -> only LazyLock stays
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor hides_the_name records_only` → 컴파일 실패(`Assumptions` 없음)
- [ ] **Step 3:** 구현한다. `on_file`이 끝나 파일이 버려진 뒤 `proc_macro2::extra::invalidate_current_thread_spans()`를 부른다. 그러지 않으면 모든 소스 글이 스레드에 남는다. 따라서 `Finding`이나 `RemovedItems`에 `Span`을 남기면 안 된다.
- [ ] **Step 4:** 기존 `walk`, `rules` 테스트의 도우미는 파일을 `Vec`에 모으고 `hold`로 거르게 한다. 파일의 `renamed_crates`를 보던 단언은 같은 값으로 `HiddenCrates`를 보게 하고, 나머지는 바꾸지 않는다.
- [ ] **Step 5:** `cargo test --locked` → PASS. 기준과 비교 → 차이 0개.
- [ ] **Step 6:** commit `"perf: drop each source file after its scan"`

### Task 5: Measure, documents and version

**Files:** Modify `README.md`, `CHANGELOG.md`, `crates/cargo-msrv-floor/Cargo.toml`, `Cargo.lock`, 설계 문서의 상태 줄

- [ ] **Step 1:** 기획 때와 같은 PC와 대상으로 잰다. 속도는 중앙값, 메모리는 힙 최고치다.

| 대상 | 0.2.0 | 목표 |
|---|---|---|
| 멤버 20개 `--check` | 8.2초 | 2초 이하 |
| 이 저장소, 옵션 없이 | 346ms | 230ms 안팎 |
| 의존성 6개 예제 `--relax-deps` | 3.0초 | 2.3초 안팎 |
| rav1e 0.8.1 `--no-deps`의 힙 | 67MB | 15MB 이하 |

목표에 못 미치면 `superpowers:systematic-debugging`으로 원인을 찾고, 그래도 안 되면 실제 값을 그대로 보고한다.

- [ ] **Step 2:** 아래 명령을 `--path`와 임시 `--root`로 바꿔 실행해 실행 파일이 3MB 아래인지 확인한다. 그다음 README의 Install 절에 넣고, 빌드가 더 오래 걸린다고 적는다. 작은따옴표를 안에 두면 PowerShell에서도 그대로 쓸 수 있다.

```sh
cargo install cargo-msrv-floor --config "profile.release.lto=true" --config "profile.release.codegen-units=1" --config "profile.release.panic='abort'"
```

- [ ] **Step 3:** README의 이 저장소 출력 예시를 새로 돌려 맞춘다.
- [ ] **Step 4:** 버전을 `0.3.0`으로 올리고 `CHANGELOG.md`에 `## 0.3.0 (날짜)`를 쓴다. 라이브러리가 없어진 것을 맨 앞에 두고, 개선 수치는 Step 1에서 잰 값만 쓴다.
- [ ] **Step 5:** `cargo test --locked`, `cargo test --locked -- --ignored`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo fmt --check` → 모두 통과. 기준과 마지막으로 비교 → 차이 0개.
- [ ] **Step 6:** commit `"docs: describe a smaller install"`, `"chore: prepare 0.3.0"`
