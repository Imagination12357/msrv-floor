# msrv-floor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rust 프로젝트의 MSRV 하한을 컴파일 없이 추려 근거와 함께 출력하는 `cargo msrv-floor`를 만든다.

**Architecture:** `msrv-floor-table`은 TOML 문자열을 내보낸다. `cargo-msrv-floor`는 `syn`으로 소스를 읽고 `cargo metadata`로 edition과 의존성을 확인한다. `table-gen`(비배포)이 `std`의 rustdoc JSON으로 표를 생성한다.

**Tech Stack:** stable Rust, `syn` 3 (`full`, `visit`), `proc-macro2` (`span-locations`), `serde`, `toml`, `clap` 4, `cargo_metadata`, `semver`, `anyhow`, `rustdoc-types`(`table-gen`만, JSON format 61에 맞는 버전 고정), 테스트용 `tempfile`

**Spec:** `msrv-floor-design.md` (저장소의 `docs/superpowers/specs/`에 함께 커밋한다)

## Global Constraints

- 컴파일, 매크로 전개, 빌드 스크립트 실행을 하지 않는다.
- 실제 필요 버전보다 높은 하한을 내지 않는다. 애매하면 무시한다.
- 분석 대상 프로젝트의 파일을 수정하지 않는다.
- 이름: `cargo-msrv-floor`, `msrv-floor-table` (`0.1.N+rust.X.Y.Z`), 도구 의존성은 `"0.1"`.
- 표 형식은 `0.1.x` 안에서 항목 추가만 하고, 도구는 모르는 항목을 무시한다.
- CLI 옵션은 `--manifest-path`, `--top <N>`(기본 10) 두 개다.
- 코드, 주석, CLI 문구, 커밋 메시지는 영어로 쓴다.

## Review Focus

1. 크레이트 최상단의 `#![cfg_attr(docsrs, ...)]`: 크레이트 전체를 건너뛰지 않는다 (Task 2).
2. 로컬 `mod std`, `use crate::x::LazyLock`: `std` API로 세지 않는다 (Task 3).
3. 파일 하나가 파싱에 실패함: 경고하고 나머지를 분석한다 (Task 2).
4. `Cargo.lock`이 낡았거나 오프라인임: 의존성만 건너뛴다. `--relax-deps`면 쓸 수 있는 쪽(낮춰 본 결과나 잠긴 버전)을 쓴다. 종료 코드 0 (Task 4, 8).
5. virtual workspace의 `Cargo.toml`: 모든 멤버를 분석해 최댓값을 낸다 (Task 4).

## Plan Rulings

설계 문서에 없어 계획에서 정한 것:

- 파일 최상단의 `#![cfg]`나, `#![cfg_attr(.., cfg(..))]`처럼 `cfg`를 붙이는 `cfg_attr`는 그 파일을 건너뛴다. 다른 `#![cfg_attr]`는 무시한다.
- glob import(`use std::sync::*`)로 들어온 이름은 판정하지 않는다.
- crate root의 `extern crate std as core;`처럼 `std`·`core`·`alloc` 이름을 바꾸면(`cfg`가 붙어도) 그 이름의 경로를 크레이트 전체에서 판정하지 않는다. `extern crate core as std;`는 하한을 높일 수 없으므로 예외다.
- 근거가 없으면 `floor: no requirement found`를 출력한다.
- 샘플 검증은 `cargo check` 대신 `rustc --emit=metadata`를 쓴다.
- workspace 멤버의 `rust-version`은 사용자의 주장이지 근거가 아니므로 보고하지 않는다. 다른 멤버의 의존성일 때도 같다.
- 실제로 쓰이는 의존성은 `cargo tree`로 고른다. `cargo metadata`의 그래프에는 dev-dependency나 다른 멤버만 켠 feature의 의존성도 들어 있어 하한을 높일 수 있다.
- `required-features`가 기본 feature로 모두 켜지지 않는 target은 분석하지 않는다.
- 의존성 근거의 위치는 잠긴 버전이면 `Cargo.lock`, 낮춰 본 결과면 `Cargo.toml`로 표시한다 (Task 8).
- `#[test]`, `#[bench]` 함수(`#[tokio::test]`처럼 경로가 `test`나 `bench`로 끝나는 속성 포함)는 제거하되 `skipped_cfg`에 넣지 않는다.
- trait이나 그 항목에 내장 속성이 아닌 속성이 있으면 `async_fn_in_trait`, `return_position_impl_trait_in_trait`, `generic_associated_types`를 판정하지 않는다.

## File Structure

```text
Cargo.toml
crates/msrv-floor-table/{Cargo.toml, src/lib.rs, table.toml}
crates/cargo-msrv-floor/src/
  main.rs      CLI, report rendering
  lib.rs       Table, Finding, analyze()
  walk.rs      module tree, cfg skipping
  rules.rs     syntax rules, std path matching
  project.rs   cargo metadata, edition, dependencies
crates/table-gen/src/main.rs
.github/workflows/{ci.yml, table.yml, release.yml}
```

---

### Task 1: Workspace and table loading

**Files:** Create `Cargo.toml`, `crates/msrv-floor-table/*`, `crates/cargo-msrv-floor/{Cargo.toml, src/lib.rs}`

**Interfaces — Produces:**

```rust
// msrv-floor-table
pub const TABLE: &str = include_str!("../table.toml");
// cargo-msrv-floor lib.rs
pub use semver::Version;
pub struct Table {
    pub rust: Version,
    pub features: HashMap<String, Version>,
    pub apis: HashMap<String, Version>,
}
impl Table { pub fn parse(toml: &str) -> anyhow::Result<Table>; }
pub struct Location { pub file: PathBuf, pub line: Option<u32> }
pub struct Finding { pub version: Version, pub label: String, pub location: Location }
```

초기 `table.toml`은 `rust = "1.0.0"` 한 줄이다. 버전은 항상 세 자리로 쓴다. 형식:

```toml
rust = "1.99.0"
[[feature]]
name = "let_else"
version = "1.65.0"
[[api]]
path = "std::sync::LazyLock"
version = "1.80.0"
```

- [ ] **Step 1: Write the failing test** (`lib.rs`)

```rust
#[test]
fn parses_table_and_ignores_unknown_keys() {
    let t = Table::parse(r#"
        rust = "1.99.0"
        future_key = 1
        [[feature]]
        name = "let_else"
        version = "1.65.0"
        extra = true
    "#).unwrap();
    assert_eq!(t.features["let_else"], Version::new(1, 65, 0));
}
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor parses_table` → FAIL (`Table` not found)
- [ ] **Step 3:** 위 타입을 구현한다.
- [ ] **Step 4:** 같은 명령 → PASS
- [ ] **Step 5:** `git add Cargo.toml crates && git commit -m "feat: add workspace and version table loading"`

### Task 2: Module tree walker

**Files:** Create `crates/cargo-msrv-floor/src/walk.rs`, test `tests/walk.rs`

**Interfaces — Produces:**

```rust
pub struct SourceFile { pub path: PathBuf, pub ast: syn::File }
pub struct Walk { pub files: Vec<SourceFile>, pub skipped_cfg: usize, pub warnings: Vec<String> }
pub fn walk(roots: &[PathBuf]) -> Walk;
```

`walk`는 `cfg`/`cfg_attr`가 붙은 노드(item, impl/trait item, field, variant, statement, expression, match arm)를 AST에서 **제거**하고 개수를 센다. 뒤 단계는 `cfg`를 신경 쓰지 않는다. `#[test]`와 `#[bench]` 함수도 제거하지만 개수에는 넣지 않는다.

- [ ] **Step 1: Write failing tests** (임시 디렉터리에 파일을 만든다)

```rust
// lib.rs: "#![cfg_attr(docsrs, feature(x))] mod a; #[cfg(test)] mod t; fn f() {}"
// plus a.rs, t.rs, stray.rs
fn follows_mod_tree_only()        // files == {lib.rs, a.rs}, skipped_cfg == 1
fn keeps_crate_with_inner_cfg_attr()  // lib.rs still contains fn f
fn resolves_mod_rs_and_path_attr()    // b/mod.rs and #[path = "c_impl.rs"] mod c;
fn warns_on_parse_error_and_continues() // broken a.rs: files == {lib.rs}, warnings.len() == 1
fn removes_test_and_bench_functions()   // outside #[cfg(test)], skipped_cfg == 0
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor --test walk` → FAIL
- [ ] **Step 3:** `syn::visit_mut::VisitMut`로 노드를 제거하고 남은 `mod` 선언을 따라간다.
- [ ] **Step 4:** 같은 명령 → PASS
- [ ] **Step 5:** `git commit -am "feat: add module tree walker with cfg skipping"` (새 파일은 먼저 `git add`)

### Task 3: Detection rules

**Files:** Create `src/rules.rs`, test `tests/rules.rs`, `tests/samples/*.rs`

**Interfaces:**
- Consumes: `SourceFile`, `Table`, `Finding`
- Produces: `pub fn scan(file: &SourceFile, table: &Table) -> Vec<Finding>`, `pub const RULES: &[&str]` (표의 feature 이름). `scan` 하나가 문법 규칙과 `std` 경로를 모두 검사한다.

#### 문법 규칙

| feature | label | AST 조건 | 버전 |
|---|---|---|---|
| `let_else` | let-else | `Local.init.diverge` | 1.65 |
| `generic_associated_types` | generic associated types | generic이 있는 trait associated type | 1.65 |
| `async_fn_in_trait` | async fn in trait | `TraitItemFn.sig.asyncness` | 1.75 |
| `return_position_impl_trait_in_trait` | impl Trait in trait return | trait fn 반환 타입의 `impl` | 1.75 |
| `inline_const` | inline const | `Expr::Const` | 1.79 |
| `async_closure` | async closure | `ExprClosure.asyncness` | 1.85 |
| `let_chains` | let chains | `&&` 안의 `Expr::Let` | 1.88 |

버전은 코드에 넣지 않고 `table.features`에서 읽는다. 표에 없는 feature는 무시한다. trait이나 그 메서드에 내장 속성이 아닌 속성이 있으면 `async_fn_in_trait`, `return_position_impl_trait_in_trait`, `generic_associated_types`는 판정하지 않는다.

- [ ] **Step 1: Write failing tests** — 규칙마다 양성/음성 샘플 한 쌍

```rust
// positive: exactly one finding with the rule's label, version and line
// negative: scan(..).is_empty()
fn detects_each_rule()
fn ignores_near_misses()   // let without else, plain trait type, a && b, const item, #[async_trait] trait
fn ignores_feature_missing_from_table()
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor --test rules` → FAIL
- [ ] **Step 3:** `syn::visit::Visit` 방문자 하나로 구현한다.
- [ ] **Step 4:** 같은 명령 → PASS
- [ ] **Step 5:** commit `"feat: add syntax feature rules"`

#### std 경로

경로의 첫 조각이 `std`, `core`, `alloc`이거나 그쪽을 가리키는 `use`의 이름일 때만 판정한다. 전체 경로와 모든 접두 경로를 표에서 찾아 가장 높은 버전 하나를 낸다. label은 찾은 경로다. 같은 scope의 로컬 정의나 다른 import가 이름을 가리면 버린다.

- [ ] **Step 6: Write failing tests** (표: `std::sync::LazyLock = 1.80.0`)

```rust
fn matches_full_path()          // std::sync::LazyLock::new(..) -> 1 finding
fn matches_through_use_alias()  // use std::sync::LazyLock as L; L::new(..)
fn ignores_local_definition()   // struct LazyLock; LazyLock
fn ignores_local_std_module()   // mod std { pub mod sync {..} } std::sync::LazyLock
fn ignores_crate_import()       // use crate::x::LazyLock; LazyLock::new(..)
fn ignores_glob_and_method()    // use std::sync::*; x.get()
```

- [ ] **Step 7:** `cargo test -p cargo-msrv-floor --test rules` → FAIL
- [ ] **Step 8:** 모듈·블록 scope별 이름 표를 만들고 경로를 해석한다.
- [ ] **Step 9:** 같은 명령 → PASS
- [ ] **Step 10:** commit `"feat: add std path matching"`

### Task 4: Project metadata

**Files:** Create `src/project.rs`, test `tests/project.rs`

**Interfaces — Produces:**

```rust
pub struct Project { pub root: PathBuf, pub targets: Vec<PathBuf>, pub findings: Vec<Finding>, pub warnings: Vec<String> }
pub fn load(manifest_path: Option<&Path>) -> anyhow::Result<Project>;
```

- target과 edition은 `cargo metadata --no-deps`에서 읽는다. 종류는 lib 계열, bin, proc-macro, custom-build만 쓴다.
- edition 근거: 2018 → 1.31, 2021 → 1.56, 2024 → 1.85. label은 `edition 2021`.
- 의존성은 `Cargo.lock`이 있을 때만 `rust-version`을 `cargo metadata --locked --filter-platform <rustc -vV host>`로 읽는다. 쓰이는 패키지는 `cargo tree --locked --edges normal,build --target <host>`로 고른다. label은 `dependency <name> <version>`.
- 패키지 manifest면 그 패키지만, virtual manifest면 모든 멤버를 본다.

- [ ] **Step 1: Write failing tests** (path 의존성만 써서 네트워크 없이 돈다)

```rust
fn reports_edition_floor()            // edition 2021 -> 1.56
fn reports_path_dependency_rust_version()  // outside the workspace, rust-version = "1.70" -> 1.70
fn skips_dev_dependency()
fn warns_without_lockfile_and_creates_none()
fn warns_on_stale_lockfile()          // Ok(..), warnings non-empty, lock unchanged
fn analyzes_all_virtual_workspace_members()
fn errors_on_missing_manifest()
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor --test project` → FAIL
- [ ] **Step 3:** `cargo_metadata::MetadataCommand`로 구현한다.
- [ ] **Step 4:** 같은 명령 → PASS
- [ ] **Step 5:** commit `"feat: add edition and dependency floors"`

### Task 5: Report and CLI

**Files:** Create `src/main.rs`; modify `src/lib.rs`; test `tests/cli.rs`, unit tests in `src/main.rs`

**Interfaces:**
- Consumes: `walk`, `rules::scan`, `project::load`
- Produces:

```rust
pub struct Analysis { pub root: PathBuf, pub findings: Vec<Finding>, pub skipped_cfg: usize, pub warnings: Vec<String> }
pub fn analyze(manifest_path: Option<&Path>, table: &Table) -> anyhow::Result<Analysis>;
// main.rs
fn render(a: &Analysis, table_rust: &Version, top: usize) -> String;
```

같은 label은 한 줄로 묶고 (파일, 줄)이 가장 앞선 위치를 보여준다. 버전 내림차순이다. 같은 버전에서는 소스와 edition 근거를 label 순으로 먼저 보여주고, 의존성은 `dependency clap 4.6.10 and 11 more`처럼 마지막에 한 줄로 묶는다. 항목 버전은 `1.80`처럼 0인 patch를 생략한다. 경로는 `root` 상대 경로다. 경고는 stderr로 보낸다.

- [ ] **Step 1: Write failing tests**

```rust
fn renders_grouped_sorted_output() {
    // unit test in main.rs; 1.65 let-else x3, 1.80 LazyLock x1, skipped_cfg = 4, top = 1
    assert_eq!(out, "floor: >= 1.80   (table: Rust 1.99.0)\n\n\
        1.80  std::sync::LazyLock  src/a.rs:3\n\n\
        ... 1 more (use --top to show more)\n\
        skipped: 4 cfg-gated items\n");
}
fn renders_extra_location_count()   // "src/b.rs:1 (+2)"
fn renders_no_requirement()         // "floor: no requirement found"
fn cli_defaults_top_to_ten()
fn cli_exits_nonzero_for_missing_manifest()
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor` → FAIL
- [ ] **Step 3:** `clap`의 cargo subcommand 형태(`cargo msrv-floor`)로 구현하고 `msrv_floor_table::TABLE`을 읽는다.
- [ ] **Step 4:** 같은 명령 → PASS
- [ ] **Step 5:** commit `"feat: add report and CLI"`

### Task 6: Table generator

**Files:** Create `crates/table-gen/{Cargo.toml (publish = false), src/main.rs}`, `crates/table-gen/tests/gen.rs`

**Interfaces — Produces:** `table-gen --json <core.json> <alloc.json> <std.json> --accepted <accepted.rs> --rust <X.Y.Z> --out <table.toml>`, stdout에 이전 표보다 새로 생긴 feature 중 `RULES`에 없는 이름을 한 줄씩 출력한다.

규칙:

- 각 crate root에서 모듈을 따라 공개 경로를 만든다. 다른 crate를 가리키는 `use`는 `paths` 맵으로 대상 JSON을 찾아 잇는다. glob은 펼친다.
- 항목을 이름으로 재수출하면 그 `use`의 `since`를 쓴다. 재수출된 모듈·타입의 하위 항목은 자기 `since`를 쓴다. 상위 경로와의 최댓값을 만들지 않는다.
- inherent 연관 함수와 연관 상수는 넣지 않는다. 옛 버전에서는 같은 경로가 확장 trait의 항목일 수 있다. 실제로 `zerocopy` 0.8.64는 `NonNull::slice_from_raw_parts`를 자체 trait으로 제공해서, 선언한 1.56보다 높은 1.70이 나왔다. enum variant는 넣는다.
- `prelude::v1` 안의 항목은 넣지 않는다. 현재 소스에는 새로 바뀐 import의 `since`만 있어서, 1.0부터 있던 `Clone` 등이 1.38로 나온다. 모듈 경로는 넣는다.
- `stable`이 아니거나 해석하지 못한 항목은 뺀다. 같은 경로에 버전이 여럿이면 가장 **낮은** 값을 쓴다.
- 경로를 모두 모은 뒤 필요 없는 항목을 뺀다. 남은 항목의 버전은 바꾸지 않는다.
  - 1.0.0 항목과, 상위 경로 중 하나보다 새롭지 않은 항목. 가장 높은 버전의 첫 경로만 보고하므로 결과가 바뀌지 않는다.
  - `core::arch::x86_64::_mm_add_ps`처럼 `arch`의 CPU별 모듈 안에 있는 항목. 표의 대부분을 차지하지만, 쓰는 코드는 거의 다 `cfg` 뒤에 있어 건너뛴다. 모듈과 `asm!` 같은 매크로는 남긴다.

- [ ] **Step 1: Write failing tests** (`staged_api`를 쓰는 작은 가짜 crate에서 뽑은 JSON fixture와 `accepted.rs`)

```rust
fn extracts_accepted_features()      // (accepted, let_else, "1.65.0", ..)
fn extracts_stable_items_and_variants()
fn skips_associated_functions_and_constants()
fn follows_cross_crate_reexports_and_globs()
fn keeps_older_version_of_moved_item()  // use since 1.7.0, item since 1.77.0 -> 1.7.0
fn skips_unstable_items()
fn output_is_sorted_and_parses_with_table()
fn lists_new_features_without_rule()
fn keeps_only_items_newer_than_their_parents()
fn removes_items_of_the_first_release()
fn removes_cpu_specific_items()
```

- [ ] **Step 2:** `cargo test -p table-gen` → FAIL
- [ ] **Step 3:** `rustdoc-types`로 구현한다.
- [ ] **Step 4:** 같은 명령 → PASS, commit `"feat: add table generator"`
- [ ] **Step 5:** `rust-src`의 `library/`를 임시 폴더로 복사하고, 그 안에서 같은 버전의 cargo로 JSON을 만든다. `rust-src`에는 `backtrace`와 vendor된 의존성이 들어 있어서 따로 받을 것은 `accepted.rs`뿐이다.

```bash
empty=$(mktemp -d)
flags="--sysroot $empty -Z force-unstable-if-unmarked"
RUSTC_BOOTSTRAP=1 RUSTFLAGS="$flags" \
  RUSTDOCFLAGS="$flags -Z unstable-options --output-format json" \
  cargo doc --no-deps --target x86_64-unknown-linux-gnu -p std --features std/panic-unwind
RUSTC_BOOTSTRAP=1 RUSTDOCFLAGS="-Z unstable-options --output-format json" \
  CARGO_TARGET_DIR=target/core-alloc \
  cargo doc --no-deps --target x86_64-unknown-linux-gnu -p core -p alloc
```

`std.json`은 `target/x86_64-unknown-linux-gnu/doc/`, 나머지는 `target/core-alloc/x86_64-unknown-linux-gnu/doc/`에 생긴다.

- [ ] **Step 6:** `table.toml`을 생성한다. `std::sync::LazyLock`이 1.80.0, `std::sync::OnceLock`이 1.70.0, `let_else`가 1.65.0인지 확인한 뒤 commit `"feat: generate initial table"`

### Task 7: Automation and acceptance

**Files:** Create `.github/workflows/{ci.yml, table.yml, release.yml}`, `crates/cargo-msrv-floor/tests/toolchains.rs`, `README.md`

- [ ] **Step 1:** `toolchains.rs`에 `#[ignore]` 테스트를 쓴다. 규칙별 양성 샘플이 표의 버전에서 성공하고 직전 minor에서 실패하는지 `rustc +X --emit=metadata`로 확인한다. `let_chains`, `async_closure`의 edition은 각각 2024, 2021이다.
- [ ] **Step 2:** `cargo test -- --ignored` → PASS (필요한 툴체인을 `rustup`으로 설치한다)
- [ ] **Step 3:** `ci.yml`: push·PR마다 `cargo test`와 `cargo clippy -- -D warnings`. `AGENTS.md`의 설명 문장이 `README.md`와 패키지 설명에 그대로 있는지도 확인한다. commit `"ci: add test workflow"`
- [ ] **Step 4:** `table.yml`의 갱신 job: 매주 실행. 먼저 최신 stable 버전을 확인해 `table.toml`의 `rust`와 같으면 아무것도 받지 않고 성공으로 끝낸다. 다르면 stable의 `rust-src`와 해당 태그의 `accepted.rs`를 받아 Task 6의 명령으로 JSON을 만들고 `table-gen`을 돌린다. 표가 바뀌면 patch를 올리고 `+rust.X.Y.Z`를 갱신한다. 같은 job에서 테스트한 뒤 PR을 만든다 (`GITHUB_TOKEN`으로 만든 PR은 CI를 다시 띄우지 않는다). 규칙 없는 feature 목록을 PR 본문에 넣는다. PR을 만들기 전에 실패해 남은 브랜치가 있으면 덮어쓰지 않는다. 표가 새 표와 같으면 그대로 PR을 만들고, 다르면 할 일을 알리며 실패한다.
- [ ] **Step 5:** `release.yml`: trusted publishing으로 배포하며 job은 둘이다. 도구 job은 사람이 `vX.Y.Z` 태그를 push할 때만 실행한다. 태그가 `Cargo.toml` 버전과 다르면 실패하고, 같으면 crates.io에 배포한 뒤 GitHub Release를 만든다. Release 본문은 `CHANGELOG.md`에서 그 버전의 부분을 가져오며, 없거나 비어 있으면 배포하기 전에 실패한다. 사용자가 알아챌 변경은 `CHANGELOG.md`에 적는다. 두 job 모두 다시 실행해도 안전하다. crates.io에 이미 있는 버전은 배포하지 않고, 빠진 GitHub Release나 태그만 만든다. 조회에 실패하면 없는 것으로 보지 않고 실패한다. 표 job은 main에서 `crates/msrv-floor-table`의 `table.toml`이나 `Cargo.toml`이 바뀔 때 실행한다. `Cargo.toml` 버전이 crates.io에 없으면 배포한다. 있으면 배포된 `table.toml`과 비교해, 다르면 실패한다 (버전을 올리지 않은 것이다). 그 뒤 태그 `table-v0.1.N+rust.X.Y.Z`가 없으면 만든다. 표의 GitHub Release는 만들지 않는다. 도구가 새 표 형식을 요구하면 표를 먼저 배포한다. 최초 배포는 사람이 한다. Commit `"ci: add release workflow"`
- [ ] **Step 6:** `README.md`에 사용법, 하한의 의미, `cargo install --force` 안내(Cargo 1.99까지)를 쓴다. Commit `"docs: add README"`
- [ ] **Step 7:** 실제 크레이트 3개 이상에서 결과가 `cargo msrv find` 값 이하인지 확인한다. 넘으면 오탐이므로 실패 테스트를 추가하고 고친다.
- [ ] **Step 8:** 남은 `table.yml`과 `toolchains.rs`를 commit `"ci: add table update workflow"`

### Task 8: Relax dependency versions

**Files:** Create `src/relax.rs`; modify `src/{project,lib}.rs`; test `tests/relax.rs`

**Interfaces — Produces:**

```rust
// project.rs: load는 target과 edition만 읽고, 의존성은 소스를 본 뒤에 따로 본다.
impl Project { pub fn add_dependencies(&mut self, floor: Option<&Version>, relax: bool); }
```

- 기본은 `Cargo.lock`의 버전이다. 아래 내용은 `--relax-deps`를 줄 때만 적용한다. 하한 아래의 안내와 `(from ...)` 표시는 설계 6절을 따른다.

- 임시 폴더에 멤버별 manifest 사본과 빈 `lib.rs`를 만든다. target과 `build`는 지우고(`proc-macro`는 유지), `links`가 있으면 빈 `build.rs`를 둔다. 같은 네이티브 라이브러리를 쓰는 의존성을 고르지 않게 하기 위해서다. 상대 `path`는 멤버면 사본, 아니면 원래 절대 경로로 바꾼다. 나머지(rename, feature, target별 의존성, `[patch]`, workspace 상속)는 그대로 Cargo에 맡긴다.
- 분석하는 패키지의 `rust-version`만 X로 바꾸고 다른 멤버의 것은 지운다. 그 뒤 `cargo generate-lockfile`을 실행하고, Task 4의 규칙으로 쓰이는 의존성을 고른다.
- 시작값에서 되면 끝낸다. 안 되면 minor 단위로 이분 탐색하고, 이때 목표는 그 minor의 마지막 patch로 본다. 가장 낮은 minor를 찾으면 patch를 하나씩 낮춰 본다. 모든 해석 결과는 `Cargo.toml`이 허용하는 조합이므로, 그중 하한이 가장 낮은 것을 쓴다.
- Cargo를 실행하는 현재 디렉터리는 바꾸지 않는다. `.cargo/config.toml`과 툴체인 선택이 그대로 적용된다.

- [ ] **Step 1: Write failing tests** (여러 버전을 담은 directory source를 써서 네트워크 없이 돈다)

```rust
fn relaxes_to_the_lowest_possible_version()  // too low a target falls back to the newest version
fn relaxes_without_lockfile()
fn stops_at_the_floor_of_the_code()
fn keeps_lockfile_when_it_is_not_higher()
fn falls_back_to_lockfile_with_warning()
fn relaxes_every_kind_of_dependency()        // workspace, path, rename, feature, target, build
fn modifies_nothing_in_the_project()
```

- [ ] **Step 2:** `cargo test -p cargo-msrv-floor --test relax` → FAIL
- [ ] **Step 3:** 구현한다. README의 `Cargo.lock` 설명을 고친다.
- [ ] **Step 4:** 같은 명령 → PASS. 이 저장소와 더 큰 프로젝트에서 시간을 잰다. commit `"feat: relax dependency versions before computing the floor"`
- [ ] **Step 5:** 완화를 선택 사항으로 바꾸고 의존성을 끌어온 곳을 보여준다. commit `"feat: make dependency relaxing opt-in"`, `"feat: show which dependency pulls in a requirement"`, `"docs: describe --relax-deps"`
