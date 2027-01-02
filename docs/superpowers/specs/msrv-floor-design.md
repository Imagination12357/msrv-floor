# msrv-floor 설계 문서

- 상태: 승인됨 (2026-12-30), 0.2.0 변경 승인됨 (2027-01-01), 0.3.0 변경 승인됨 (2027-01-02)
- 작성일: 2026-12-30
- **[내 판단]** 표시는 대화에서 정하지 않고 작성자가 채운 항목이다.

## 1. 의도

Rust 프로젝트의 MSRV **하한**을 컴파일 없이 빠르게 추린다. 결과는 "최소 이 버전 이상 필요"이며 정확한 MSRV가 아니다. 정확한 값은 `cargo-msrv`로 확인한다.

## 2. 목표와 비목표

**목표**

- 컴파일 없이 정적으로 분석한다.
- 하한과 그 근거(파일, 줄)를 보여준다.
- 새 Rust 릴리스를 CI로 따라간다.

**비목표**

- 정확한 MSRV 탐색
- 타입 추론이 필요한 메서드 호출 판정
- 매크로 전개, 빌드 스크립트 실행

**실패로 보는 것:** 실제 필요 버전보다 높은 하한을 내는 것. 판단이 애매하면 무시한다.

## 3. 접근 방식

| 방식 | 장점 | 단점 |
|---|---|---|
| **A1. `syn` + 버전 표 (선택)** | 빠르고 작다. stable Rust로 만든다 | 메서드 호출을 놓친다 |
| A2. `ra_ap_*` | 메서드 호출까지 해석한다 | 무겁고 API가 자주 바뀐다 |
| A3. 컴파일러 연동 | 해석이 정확하다 | 빌드가 필요해 의도와 맞지 않는다 |

## 4. 구성

| 크레이트 | 역할 | 버전 |
|---|---|---|
| `cargo-msrv-floor` | CLI (`cargo msrv-floor`) | 독립 SemVer, 코드가 바뀔 때만 증가 |
| `msrv-floor-table` | 버전 표 (TOML 문자열 하나를 내보냄) | `0.1.N+rust.X.Y.Z`, 배포할 때마다 N 증가 |

- **[내 판단]** 저장소 하나의 Cargo workspace에 둔다.
- 도구는 CLI로만 낸다. 라이브러리는 0.3.0에서 없앴다. 다른 프로그램은 CLI의 출력을 쓴다.
- 기본 릴리스 프로필은 Cargo의 기본값을 쓴다. 작은 실행 파일을 원하는 사용자는 `cargo install --config`로 바꾸며, 방법은 README에 적는다.
- 도구는 `msrv-floor-table = "0.1"`에 의존한다. 표는 빌드할 때 바이너리에 들어간다.
- 표 형식은 `0.1.x` 안에서 항목 추가만 허용한다. 호환이 깨지면 `0.2.0`으로 올린다.
- 도구는 모르는 항목을 무시한다.
- 결과에 나올 수 없는 항목은 표에 넣지 않는다. 1.0.0부터 있던 API와 상위 경로보다 새롭지 않은 API가 그렇다.
- Cargo 1.99까지는 이미 설치한 사용자가 `cargo install --force`를 해야 새 표를 받는다. `--locked` 설치는 잠긴 표를 쓴다.
- Cargo 1.100부터는 `cargo install`이 항상 패키지에 든 `Cargo.lock`을 쓰므로, 도구의 새 버전이 나와야 새 표를 받는다.
- 0.3.0 이후 계획: `--latest-table` 같은 옵션을 주면 Cargo로 crates.io에서 최신 `msrv-floor-table`을 받아 쓴다. 받지 못하면 내장된 표를 쓴다. 그다음은 JSON 출력이며 형식은 아직 정하지 않았다.

## 5. 판정 규칙

하한은 확인된 모든 근거 중 가장 높은 버전이다.

| 근거 | 방법 |
|---|---|
| 문법 기능 | 도구에 작성한 감지 규칙 + 표의 버전 |
| `std`·`core`·`alloc` API | 명시된 경로와 `use`로 확인되는 경로만. `Type::function` 같은 연관 함수와 상수, `core::arch::x86_64::_mm_add_ps` 같은 CPU 전용 항목, 1.0.0부터 있던 API는 제외 |
| `edition` | `Cargo.toml` (workspace 상속 포함) |
| 의존성 `rust-version` | `Cargo.lock`의 버전을 `cargo metadata`로 읽는다. `--relax-deps`를 주면 더 오래된 버전으로 낮춰 본다 |

**[내 판단]** 하한을 잘못 높이지 않기 위한 규칙:

- `cfg`, `cfg_attr`나 `rustversion` 크레이트의 속성이 붙은 코드는 건너뛰고, 건너뛴 개수를 출력한다. 플랫폼·feature 코드가 빠지므로 하한이 낮아질 수 있다.
- `#[test]`, `#[bench]`와 `#[tokio::test]`처럼 경로가 `test`나 `bench`로 끝나는 속성이 붙은 함수도 건너뛴다. 일반 빌드에 들어가지 않기 때문이다. `cfg` 코드가 아니므로 건너뛴 개수에는 넣지 않는다.
- trait이나 그 메서드에 내장 속성이 아닌 속성(예: `#[async_trait]`, `#[nougat::gat]`)이 있으면 trait의 `async fn`, 반환 위치 `impl Trait`, generic associated type을 판정하지 않는다. 외부 매크로가 코드를 바꿀 수 있다.
- 같은 이름의 로컬 정의나 import가 있으면 `std`로 보지 않는다.
- 건너뛴 코드가 정의하거나 import한 이름은 다른 빌드에 있을 수 있으므로, 그 범위에서 뜻이 달라질 수 있으면 판정하지 않는다. 건너뛴 glob import도 glob import로 친다.
- edition 2015의 `use`는 크레이트 루트에서 시작하므로 같은 모듈의 다른 이름을 따라가지 않는다.
- `core`, `alloc`, `std`라는 이름이 다른 것을 뜻할 수 있으면 그 이름의 경로를 판정하지 않는다.
  - glob import가 그 이름을 가져올 수 있으면 그 범위에서 적용한다. `std`와 `core`는 패키지의 어느 모듈에 그 이름이 있을 때만 그렇게 본다.
  - `Cargo.toml`의 의존성이나 경로 의존성의 `[lib]`가 그 이름이거나, edition 2015 크레이트의 루트에 그 이름이 있으면 패키지 전체에 적용한다.
- `lib`, `bin`, `build.rs`에서 `mod` 트리를 따라간 파일만 본다. `tests`, `examples`, `benches`는 제외한다.
- 의존성 하한은 기본으로 `Cargo.lock`에 잠긴 버전에서 읽는다. 새로 해석하지 않으므로 빠르고 결과가 일정하다. `Cargo.lock`을 쓸 수 없으면 의존성 검사를 건너뛰고 `--relax-deps`를 안내한다.
- `--relax-deps`를 주면 `Cargo.toml`이 허용하는 더 오래된 버전으로 낮출 수 있는지 본다.
  - 소스와 edition의 하한에서 시작해, 쓰이는 의존성의 `rust-version`이 모두 X 이하가 되는 가장 작은 X를 찾는다. 해석은 Cargo의 `incompatible-rust-versions = "fallback"`에 맡긴다. 목표가 너무 낮으면 Cargo가 최신 버전으로 돌아가므로 한 번만 해석해서는 안 된다.
  - 잠긴 버전의 하한이 이미 소스와 edition의 하한 이하면 결과가 바뀌지 않으므로 해석하지 않는다.
  - 낮춰 본 결과는 잠긴 버전의 하한보다 낮거나 같을 때만 쓴다.
  - 실패하면(오프라인, 1.84보다 오래된 Cargo 등) `Cargo.lock`의 버전을 쓰고 알린다. `Cargo.lock`도 쓸 수 없으면 의존성 검사를 건너뛰고 알린다.
  - Cargo의 선택은 최적해가 아니다. 더 낮은 조합이 있어도 못 찾을 수 있다.
- 프로젝트 파일은 수정하지 않는다. 해석은 임시 폴더에서 하고 네트워크를 쓸 수 있다.
- 의존성은 기본 feature의 normal·build 의존성만 현재 호스트 기준으로 본다.
- `--no-deps`를 주면 의존성을 읽지 않고 코드와 edition만 본다. `Cargo.lock`이 없어도 경고하지 않는다. 리포트, `minimal` 출력, `--check`에 똑같이 적용된다.
- 파싱할 수 없는 파일은 경고하고 계속한다.

**속도와 메모리** (0.3.0):

- workspace에 대한 Cargo 조회는 한 번만 하고 멤버끼리 나눠 쓴다. `cargo tree`는 켜지는 feature가 달라서 멤버마다 부른다.
- 서로 기다릴 필요 없는 Cargo 호출은 동시에 한다. 출력과 경고는 차례대로 불렀을 때와 같다.
- 소스 파일은 하나씩 검사하고 바로 버린다. 패키지를 다 봐야 아는 이름 조건은 마지막에 적용한다.

## 6. 출력

예시 (형식은 구현자가 다듬는다):

```text
floor: >= 1.80   (table: Rust 1.99.0)

1.80  std::sync::LazyLock   src/cache.rs:3 (+11)
1.75  async fn in trait     src/io.rs:20
1.65  let-else              src/parse.rs:41 (+37)

... 14 more (use --top to show more)
skipped: 4 cfg-gated items
```

- 기능별로 한 줄만 보여준다. 첫 위치를 표시하고 나머지는 `(+N)`으로 묶는다.
- 버전이 높은 순으로 정렬한다. 같은 버전의 의존성은 다른 근거 뒤에 한 줄로 묶는다.
- 직접 선언하지 않은 의존성은 무엇이 끌어왔는지 `dependency anstyle 1.0.8 (from clap)`처럼 보여준다. 여럿이면 `(from clap and 2 others)`로 줄인다. 다른 workspace 멤버가 선언한 의존성도 직접 선언한 것으로 본다.
- 의존성만으로 하한이 정해졌으면 하한 아래에 코드에 필요한 버전을 보여준다. 잠긴 버전이면 `--relax-deps`를 안내하고, 낮춰 본 결과면 추정값이라고 알린다.
- 의존성의 위치는 낮춰 본 결과면 `Cargo.toml`, 잠긴 버전이면 `Cargo.lock`이다.
- `--top <N>`으로 표시 개수를 정한다. 기본값은 10이다.
- 경고와 오류는 stderr에, 결과는 stdout에 쓴다.

**옵션**

| 옵션 | 뜻 | 같이 못 쓰는 옵션 |
|---|---|---|
| `--manifest-path <PATH>` | 분석할 프로젝트의 `Cargo.toml`. 기본은 현재 디렉터리에서 탐색 | |
| `--top <N>` | 표시할 근거 개수. 기본 10. `minimal`에서는 쓰이지 않는다 | |
| `--relax-deps` | 더 오래된 의존성 버전을 찾는다 | `--no-deps` |
| `--no-deps` | 의존성을 무시한다 | `--relax-deps` |
| `--output-format <FORMAT>` | `human`(기본) 또는 `minimal`. 별칭 `--format`을 도움말에 보여준다 | `--check` |
| `--check` | 선언한 `rust-version`이 하한보다 낮으면 실패한다 | `--output-format` |

- `--output-format minimal`은 cargo-msrv와 이름을 맞춘 것이다. 나중에 JSON은 `json` 값으로 추가할 수 있다.
- `--no-deps`는 `cargo metadata`, `cargo doc`과 이름을 맞춘 것이다.

**`--output-format minimal`**

- stdout에 `1.80.0`처럼 세 자리 버전 한 줄만 쓴다. cargo-msrv의 `--min`이 세 자리만 받기 때문이다.
- 근거가 없으면 `1.0.0`을 쓴다. 하한으로 틀리지 않고, 스크립트가 빈 값을 받지 않는다.
- 낮춰 본 의존성이 하한을 정했으면 추정값이라고 stderr에 알린다.

**`--check`**

```text
axum-core: rust-version 1.57 is below the floor 1.65

1.65  let-else  src/extract/request_parts.rs:96
```

- 리포트에 나오는 하한과 비교한다. 의존성도 들어가며, 빼려면 `--no-deps`를 쓴다.
- 통과한 패키지는 `axum-core: ok (rust-version 1.65, floor 1.60)` 한 줄이다. 근거가 없으면 `floor` 자리에 `no requirement found`를 쓴다.
- 실패한 패키지는 선언한 버전보다 높은 근거만 `--top`개까지 보여준다. 의존성만으로 하한이 정해졌으면 리포트와 같은 안내를 붙인다.
- virtual workspace는 멤버마다 따로 분석해 비교한다. 전체 하한과 비교하면 다른 멤버 때문에 실패할 수 있다.
- `rust-version`이 없는 멤버는 `xtask: skipped (no rust-version)`으로 알리고 넘어간다. 선언한 패키지가 하나도 없으면 오류다.
- 하나라도 실패하면 전체가 실패한다. 나머지 멤버도 끝까지 확인한다.

**종료 코드**

| 코드 | 뜻 |
|---|---|
| 0 | 성공. `--check`면 모두 통과 |
| 1 | `--check` 실패 |
| 2 | 오류: 잘못된 옵션, 읽을 수 없는 프로젝트, 출력 실패 등 |

- POSIX의 `cmp`, `grep`과 같은 방식이다. `sysexits.h`의 코드는 이식성이 없어 쓰지 않는다.
- 파일 하나를 파싱하지 못하는 것 같은 경고는 종료 코드를 바꾸지 않는다. 일부를 못 봐도 하한은 여전히 맞다.
- stdout에 쓰지 못하면(닫힌 파이프 포함) 패닉하지 않고 2로 끝난다.

## 7. 표 갱신 자동화

1. 매주 새 stable 릴리스를 확인한다.
2. 같은 버전의 `rust-src`를 `RUSTC_BOOTSTRAP=1 rustdoc`으로 JSON 문서로 만들고, `stability.since`에서 `core`·`alloc`·`std` API를 추출한다.
3. `compiler/rustc_feature/src/accepted.rs`에서 언어 기능 목록을 추출한다.
4. 테스트한다.
5. PR을 만든다. 새 언어 기능은 PR 본문에 나열한다.
6. 사람이 머지하면 `msrv-floor-table`을 배포한다.

새 문법 감지 규칙은 수동으로 작성하며 도구 릴리스가 필요하다.

## 8. 검증 기준

- 감지 규칙마다 양성 샘플과 음성 샘플 테스트가 있다.
- 양성 샘플은 표의 버전에서 `cargo check`가 성공하고 직전 버전에서 실패한다.
- 오탐 사례(로컬 `LazyLock`, `cfg` 코드, 컴파일되지 않는 `.rs` 파일)가 하한을 올리지 않는다.
- 실제 크레이트 몇 개에서 결과가 `cargo-msrv` 값 이하이다.
- 성능만 바꾸는 버전은 여러 크레이트에서 stdout, stderr, 종료 코드가 이전 버전과 같다.

## 9. 구현자 재량

파서 내부 구조, TOML 스키마, 출력 세부 형식, 도구 자체의 MSRV, CI의 배포 인증 방식.
