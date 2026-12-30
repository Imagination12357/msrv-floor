# Sleuth Audit — msrv-floor — SA-002

**Complete** · `e750a54acd916029a2175f684e8772e97cc6df2e` · 검토 단위 8/8

## 핵심 결과

**확정 10건 중 6건은 실제로 필요하지 않은 Rust 버전을 하한으로 제시한다.** [SA-002-005](#sa-002-005), [SA-002-006](#sa-002-006), [SA-002-007](#sa-002-007), [SA-002-008](#sa-002-008), [SA-002-014](#sa-002-014), [SA-002-018](#sa-002-018)에서 조건부 제거 또는 이름 해석 때문에 다른 코드가 표준 API로 잡힌다. 특히 파일 전체를 제외하는 속성과 지역 import를 먼저 확인할 가치가 있다. 둘 다 외부 패키지 없이 작은 입력으로 검증할 수 있다.

표 갱신·배포에서는 버전만 고친 커밋에 배포가 재개되지 않는 문제와 재시도 중 브랜치의 추가 커밋이 덮이는 문제를 확인했다. 완화 탐색은 패치 버전을 목표로 질의하지 않는다. 복사 과정에서 links 제약이 사라질 때 실제로 어떤 버전이 선택되는지는 추가 확인이 필요하다.

| 영향 | Confirmed | Probable | Possible | Unknown | 합계 |
|---|---:|---:|---:|---:|---:|
| Critical | 0 | 0 | 0 | 0 | 0 |
| Important | 8 | 4 | 1 | 0 | 13 |
| Minor | 2 | 2 | 0 | 0 | 4 |
| Unknown | 0 | 0 | 0 | 0 | 0 |
| 합계 | 10 | 6 | 1 | 0 | 17 |

정적 경로로 확정한 항목과 실행 확인이 필요한 항목을 구분했다. 표에서 제외한 반증 1건은 아래에 기록했다. 모든 예시는 검증 조건이며 이번 감사에서 빌드하거나 실행한 로그는 없다.

## SA-001과의 차이

이전 감사 기준은 `886541d`이다. 현재 코드의 실제 분기와 테스트 입력을 [SA-001 기록](../001/report.md)에 대조했다.

- **새로 구분한 15건**에는 기존 결함이 발생했던 영역의 다른 입력도 포함된다. 발견 시점으로 도입 버전을 단정할 수 없다.
- **기존 의심 2건**은 [SA-002-010](#sa-002-010)과 [SA-002-011](#sa-002-011)이다. 앞선 감사의 007과 009가 해당한다. 이전 실행 결과는 이번 감사의 실행 근거로 세지 않았다.
- 이전 001–006과 008의 원래 사례를 처리하는 코드가 있다. 적용 범위와 예외는 아래 검토 단위 및 각 관련 항목에 기록했다.

## 상세 결과

### Important / Confirmed

<a id="sa-002-005"></a>

#### SA-002-005 — 파일 안쪽 cfg_attr가 파일 전체를 제거해도 내용을 검사한다

- **위치** `crates/cargo-msrv-floor/src/walk.rs:89-93,250-256,307-311`
- **조건** lib.rs의 mod gated;가 읽는 gated.rs를 #![cfg_attr(all(), cfg(any()))]와 use std::sync::LazyLock; 두 줄로 구성한다.
- **영향** 항상 제외되는 모듈의 import가 하한을 1.80으로 올린다. 이 파일은 skipped에도 잡히지 않는다.
- **근거** 인자가 없는 all()은 참이므로 cfg(any())가 적용되고 any()는 거짓이다. 파일 경계에서는 이름이 cfg인 속성만 검사한다. Cleaner는 하위 item의 속성만 검사하고 rules.rs:227,246-250은 파일 속성을 무시하고 import를 보고한다. table.toml:162888-162889는 1.80이다. tests/walk.rs의 keeps_crate_with_inner_cfg_attr는 feature(x)를 붙이는 경우여서 코드 제거를 다루지 않는다.

<a id="sa-002-006"></a>

#### SA-002-006 — Cargo에서 바꾼 rustversion 이름을 조건부 속성으로 인식하지 못한다

- **위치** `crates/cargo-msrv-floor/src/walk.rs:173-229,250-256`, `crates/cargo-msrv-floor/src/project.rs:159-175`
- **조건** Cargo.toml에서 rv = { package = "rustversion", version = "1" }로 선언하고 소스에 #[rv::since(1.80)] use std::sync::LazyLock;을 둔다.
- **영향** 1.80 이전에는 사라지는 import가 남아 1.80을 요구한다. README의 rustversion 제외 약속과 다르다.
- **근거** 초기 이름 집합은 rustversion 하나이며 같은 파일의 use와 extern crate로만 확장된다. project.rs는 표준 크레이트명만 전달하고 rv를 전달하지 않는다. 속성이 통과하면 rules.rs:246-250과 표 162888-162889가 1.80을 낸다. tests/walk.rs의 removes_rustversion_nodes는 Rust 소스 안에서 붙인 별칭을 다룬다.
- **관련 항목** [SA-001-001](../001/report.md)

<a id="sa-002-007"></a>

#### SA-002-007 — 조건부 로컬 import를 지우면 바깥의 표준 모듈 별칭이 다시 보인다

- **위치** `crates/cargo-msrv-floor/src/walk.rs:284-299`, `crates/cargo-msrv-floor/src/rules.rs:50-65,129-156,238-244`
- **조건** 바깥에 use std::sync as api; mod compat { pub struct LazyLock; }를 둔다. 함수 안에는 #[cfg(all())] use crate::compat as api; let _: Option<api::LazyLock> = None;를 둔다.
- **영향** 항상 활성인 지역 import가 가린 이름이 바깥의 std::sync로 해석되어 로컬 타입에 1.80을 요구한다.
- **근거** keep_stmt가 지역 use를 삭제한다. renamed_std_crates는 std, core, alloc만 보존하므로 api가 사라진다. 블록 Scope에 api가 없으면 resolve_name은 외부 api를 따라가고 표 162888-162889에 도달한다. tests/rules.rs의 ignores_crate_import는 삭제되지 않는 지역 use만 확인한다. SA-001-003의 리터럴 core 가림과 달리 임의 별칭에서 발생한다.
- **관련 항목** [SA-001-003](../001/report.md), [SA-002-014](#sa-002-014)

<a id="sa-002-008"></a>

#### SA-002-008 — glob으로 가져온 로컬 std를 표준 라이브러리로 단정한다

- **위치** `crates/cargo-msrv-floor/src/rules.rs:129-156,359-366`
- **조건** edition 2021의 #![no_std] 라이브러리에 mod shim { pub mod std { pub mod sync { pub struct LazyLock; } } } use crate::shim::*; pub type T = std::sync::LazyLock;를 둔다.
- **영향** 실제 std를 쓰지 않는 라이브러리에서 로컬 구조체 때문에 1.80이 하한으로 나온다.
- **근거** no_std로 암시적 std가 없고 glob이 shim::std를 가져온다. Scope에는 has_glob만 남고 resolve_name의 최종 hidden은 alloc에만 적용된다. std를 허용한 뒤 table.toml:162888-162889가 매치된다. tests/rules.rs의 ignores_glob_and_method는 glob 뒤 std를 허용하지만 실제 로컬 모듈이 있는 경우를 배제하지 못한다.

<a id="sa-002-014"></a>

#### SA-002-014 — edition 2015의 루트 상대 use가 자식 모듈의 임의 별칭을 따라간다

- **위치** `crates/cargo-msrv-floor/src/walk.rs:98-103`, `crates/cargo-msrv-floor/src/rules.rs:50-65,118-149,229-249`
- **조건** edition 2015 루트에 mod compat { pub struct LazyLock; } mod child { use std::sync as compat; use compat::LazyLock; }를 둔다.
- **영향** 두 번째 use는 루트의 로컬 타입을 가져오는데 스캐너는 std::sync::LazyLock으로 해석해 1.80을 보고한다.
- **근거** 2015 use가 루트에서 시작한다는 규칙은 tests/walk.rs에도 명시돼 있다. 루트 이름 수집은 STD_CRATES로 한정되어 compat가 전달되지 않는다. child에 진입하면서 부모 Scope를 교체하고 use도 일반 경로처럼 해석하므로 같은 모듈의 compat 별칭을 따라간다. SA-001-004의 루트 이름이 core인 경우와 달리 현재의 보호 조건을 통과한다.
- **관련 항목** [SA-001-004](../001/report.md), [SA-002-007](#sa-002-007)

<a id="sa-002-015"></a>

#### SA-002-015 — 표 버전만 바로잡는 후속 커밋으로는 배포가 재개되지 않는다

- **위치** `.github/workflows/release.yml:6-12,79-104`
- **조건** main에서 표를 바꾸고 패키지 버전을 그대로 두어 이미 배포된 표와의 비교가 실패한다. 다음 커밋은 crates/msrv-floor-table/Cargo.toml과 Cargo.lock의 버전만 수정한다.
- **영향** 내용과 버전을 바로잡아도 배포와 태그 생성이 실행되지 않는다. 이전 실행을 재시도하면 이전 버전을 다시 검사한다.
- **근거** push의 paths에는 table.toml 하나만 있다. 첫 push는 90-94행에서 중단되고 두 번째 push에는 해당 경로가 없다. 이 워크플로에는 수동 실행 트리거도 없다. 일반 자동 갱신은 세 파일을 같이 바꾸므로 이 문제는 버전만 복구하는 경우에 한정된다.
- **관련 항목** [SA-001-008](../001/report.md)

<a id="sa-002-016"></a>

#### SA-002-016 — 표 갱신 재시도가 기존 원격 브랜치의 후속 커밋도 덮어쓴다

- **위치** `.github/workflows/table.yml:43-50,110-119`
- **조건** 브랜치 push 뒤 PR 생성 전에 실패한다. 누군가 같은 원격 table-<버전> 브랜치에 보완 커밋을 추가하고 아직 PR이 없는 상태에서 재시도한다.
- **영향** main에서 다시 만든 브랜치로 원격 참조가 교체된다. 보완 커밋이 해당 브랜치와 새 PR에서 사라진다.
- **근거** 기존 PR 수만 확인한다. 새 runner에서 현재 기준 커밋으로 로컬 브랜치를 생성한 후 원격 tip이나 기존 변경을 확인하지 않고 --force로 push한다. PR이 이미 존재하면 방지되지만 제시한 경우에는 보호되지 않는다. 강제 push가 허용되는 브랜치에 한하며 객체 자체의 영구 소실을 단정하지 않는다.

<a id="sa-002-018"></a>

#### SA-002-018 — 패키지명 접두사만으로 표준 크레이트 별칭 보호를 해제한다

- **위치** `crates/cargo-msrv-floor/src/project.rs:159-170`, `crates/cargo-msrv-floor/src/rules.rs:153-166`
- **조건** edition 2021의 [dependencies]에 core = { package = "rustc-std-workspace-poly", path = "../poly" }를 둔다. 이 로컬 패키지가 자체 error::Error trait을 제공하고 소비자가 impl core::error::Error for S {}를 쓴다.
- **영향** 실제 표준 라이브러리를 재수출하지 않는 path 의존성을 표준 core로 보아 1.81을 요구한다.
- **근거** 166행의 starts_with 검사는 rename을 읽기도 전에 이 의존성을 제외한다. 이름의 나머지 부분, source, 실제 재수출 여부는 확인하지 않는다. 다른 이름의 poly는 tests/project.rs:156-177처럼 core를 보호한다. 이 경우에는 core가 그대로 해석되어 table.toml:77768-77769의 1.81이 선택된다. SA-002-001과 달리 명시적 rename이 있어도 발생한다.
- **관련 항목** [SA-001-005](../001/report.md), [SA-002-001](#sa-002-001)

### Important / Probable

<a id="sa-002-001"></a>

#### SA-002-001 — 패키지명과 라이브러리명이 다르면 로컬 core를 표준 크레이트로 해석한다

- **위치** `crates/cargo-msrv-floor/src/project.rs:159-175`, `crates/cargo-msrv-floor/src/rules.rs:153-166`
- **조건** edition 2021에서 이름이 poly인 경로 의존성을 rename 없이 사용한다. poly의 [lib] name은 core이며 pub mod error { pub trait Error {} }를 제공한다. 소비자는 impl core::error::Error for S {}를 쓴다.
- **영향** 실제 의존성의 trait을 표의 core::error로 잘못 보고 1.81을 요구할 수 있다.
- **근거** source_package는 rename 또는 패키지명만 수집한다. no_deps 결과에서 의존 라이브러리의 target 이름을 읽지 않는다. 따라서 poly가 필터에서 빠지고 core가 표준 이름으로 남는다. table.toml:77768-77773과 rules.rs:96-113에서 1.81을 선택한다. tests/project.rs:156-177은 명시적 rename만 다룬다. Cargo가 이 구성에서 넘기는 실제 extern 이름과 컴파일 결과는 실행 확인하지 못했다.
- **관련 항목** [SA-001-005](../001/report.md), [SA-002-018](#sa-002-018)
- **다음 검증** 서로 다른 패키지명과 [lib] name을 가진 path fixture로 trait 고유 상수의 참조와 CLI 결과를 대조한다.

<a id="sa-002-004"></a>

#### SA-002-004 — 복사본이 links 제약을 잃어 원본에서 불가능한 버전을 선택할 수 있다

- **위치** `crates/cargo-msrv-floor/src/relax.rs:109-117,155-175,226-242`
- **조건** 루트에 links = "native"와 build.rs가 있다. dep = "1"의 구버전도 같은 links와 자체 build.rs를 갖고 1.60을 지원하며, 잠긴 신버전은 links 없이 1.90을 요구한다. 코드 하한은 1.60이다.
- **영향** 동일한 native 라이브러리를 두 패키지가 소유하는 조합을 원본에서는 해석할 수 없다. 완화 보고서에는 그 조합의 1.60이 채택될 수 있다.
- **근거** strip이 멤버의 links를 지우고 build를 false로 설정한다. 외부 의존성의 manifest는 유지된다. 복사본에서는 중복이 사라지고 project.rs:76-80,133-143에서 최대 버전만 비교한다. tests/relax.rs:322-409는 links가 있으나 충돌하는 후보가 없다. 실제 Cargo가 이 후보 집합을 선택하는 과정은 실행 미검증이다.
- **다음 검증** 같은 links를 가진 구버전과 links가 없는 신버전으로 로컬 registry를 구성하고, 완화 결과의 구버전을 원본에서 고정했을 때 해석이 실패하는지 확인한다.

<a id="sa-002-009"></a>

#### SA-002-009 — 배열 길이 안의 별도 함수 인자를 trait 반환 impl Trait으로 센다

- **위치** `crates/cargo-msrv-floor/src/rules.rs:186-197,488-498`
- **조건** trait T { fn f() -> [u8; { fn helper(_: impl Copy) {} 1 }]; }처럼 길이를 계산하는 블록에 로컬 함수를 선언한다.
- **영향** 반환형은 길이 1인 배열인데도 trait 반환 impl Trait 근거로 1.75를 요구한다.
- **근거** Finder가 반환 타입 아래의 모든 TypeImplTrait을 찾는다. 배열 길이의 블록, 별도 ItemFn, 인자 타입으로 내려가는 재귀를 중단하지 않는다. trait_item이 이 결과를 표 688-689의 기능에 연결한다. tests/rules.rs의 ignores_near_misses는 trait 메서드 자체의 인자만 구분한다. 이 예시의 1.74 컴파일은 확인하지 않았다.
- **다음 검증** 동일한 trait만 있는 edition 2021 라이브러리를 1.74에서 확인하고 scanner의 label과 대조한다.

<a id="sa-002-013"></a>

#### SA-002-013 — enum의 새 variant와 같은 이름의 확장 trait 상수를 구분하지 않는다

- **위치** `crates/table-gen/src/main.rs:201-210`, `crates/cargo-msrv-floor/src/rules.rs:96-113,252-265`, `crates/msrv-floor-table/table.toml:158844-158845`
- **조건** use std::io::ErrorKind; trait Compat: Sized { const StorageFull: Self; } impl Compat for ErrorKind { const StorageFull: Self = ErrorKind::Other; } fn f() -> ErrorKind { ErrorKind::StorageFull }처럼 구버전 호환 상수를 제공한다.
- **영향** 구버전에서는 trait 상수로 해석 가능한 표현식을 1.83부터 있는 variant로 간주한다.
- **근거** 생성기는 확장 trait과 충돌할 수 있어 inherent 상수를 제외하지만 enum variants는 넣는다. ErrorKind는 1.0이고 StorageFull은 1.83이다. 스캐너는 타입을 해석하지 않고 끝까지 일치하는 경로를 택한다. tests/gen.rs:76-99,145-159는 variant 포함과 연관 상수 제외를 각각 확인한다. 1.82에서 이 호환 상수로 컴파일되는지는 미검증이다.
- **다음 검증** 동일한 코드를 Rust 1.82와 1.83에서 확인하고 CLI가 제시한 근거와 비교한다.

### Important / Possible

<a id="sa-002-011"></a>

#### SA-002-011 — 외부 속성이 감싼 모듈의 trait 규칙이 그대로 실행된다

- **위치** `crates/cargo-msrv-floor/src/rules.rs:229-236,274-282,502-523`
- **조건** 모듈에 붙인 외부 속성 매크로가 내부의 async fn을 일반 메서드로 변환하거나 모듈을 없앤다.
- **영향** 변환 전의 trait만 보고 1.75를 요구할 가능성이 있다.
- **근거** SA-001-009와 같이 모듈 방문은 스코프만 바꾸고 only_builtin 검사는 trait과 항목에만 적용된다. 매크로 전개는 비목표다. 저장소 안에서 실제 대체 동작을 보이는 매크로 구현과 구버전 빌드 조합을 찾지 못해 일반적인 오탐으로 확정하지 않았다.
- **관련 항목** [SA-001-009](../001/report.md)
- **다음 검증** 모듈을 변환하는 속성 매크로 fixture와 1.74 빌드 결과를 대조한다.

### Minor / Confirmed

<a id="sa-002-002"></a>

#### SA-002-002 — 기본 feature로 활성화된 바이너리도 분석에서 빠진다

- **위치** `crates/cargo-msrv-floor/src/project.rs:159-160,178-187`
- **조건** edition 2021 패키지에서 [features] default = ["f"], f = []이고 유일한 [[bin]]에 required-features = ["f"]를 둔다. main.rs만 std::sync::LazyLock을 import한다.
- **영향** 기본 빌드에 포함되는 진입점을 통째로 누락한다. 다른 근거가 없다면 1.80 대신 edition의 1.56만 남고 누락 경고도 없다.
- **근거** is_built는 required_features가 비어 있어야 한다. 활성 여부를 조회하지 않고 targets에서 제외하면 lib.rs:95-101의 walk에 전달되지 않는다. tests/project.rs:129-153은 f가 기본으로 켜지지 않는 경우다. 하한 자체를 높이지 않지만 기본 빌드 대상의 명시적 경로를 놓친다.

<a id="sa-002-003"></a>

#### SA-002-003 — 완화 탐색에서 패치 버전 경계를 시도하지 않는다

- **위치** `crates/cargo-msrv-floor/src/relax.rs:32-58`
- **조건** 코드 하한이 1.56이고 dep = "1"에 후보가 둘뿐이다. dep 1.0.0은 1.70.1 이상, dep 1.1.0은 1.71.0 이상을 요구한다. 잠긴 버전은 1.1.0이다.
- **영향** 1.70.1을 목표로 하면 구버전을 선택할 수 있는데도 1.71을 최선의 추정치로 반환한다.
- **근거** Cargo가 목표 이하를 우선하고 없으면 최신을 고르는 프로젝트의 해석 계약을 적용했다. 첫 결과와 상한은 1.71.0이다. last=70, low=56이므로 목표 minor는 63, 67, 69, 70이고 patch는 모두 0이다. 매번 최신으로 돌아가고 low=70에서 종료한다. 1.70.1은 탐색 목표로 생성되지 않는다. 목표 목록은 정적으로 확정했고 반환 버전 예시는 위 해석 계약을 전제로 한다. tests/relax.rs:127-155에는 1.70.1 후보가 있지만 그 다음 경계는 1.80이다. 추정치라는 고지가 있어 영향은 제한된다.

### Minor / Probable

<a id="sa-002-010"></a>

#### SA-002-010 — core::array::TryFromSliceError에 상위 모듈 1.35가 적용된다

- **위치** `crates/cargo-msrv-floor/src/rules.rs:96-113`, `crates/msrv-floor-table/table.toml:77432-77441`
- **조건** edition 2018에서 use core::array::TryFromSliceError;를 사용하고 더 높은 근거는 없다.
- **영향** 타입 버전 1.34보다 한 릴리스 높은 1.35를 보고한다. 1.34에서 실제로 경로가 허용되면 과대 판정이다.
- **근거** SA-001-007에서 보고한 표의 버전 차이와 접두 경로 최대값 선택을 현재 파일에서 다시 확인했다. 1.34의 컴파일러가 마지막 항목만 확인한다는 것은 이전 감사의 근거이고 이번에는 외부 소스나 툴체인으로 검증하지 않았다.
- **관련 항목** [SA-001-007](../001/report.md)
- **다음 검증** Rust 1.34.0에서 해당 import가 허용되는지 확인한다.

<a id="sa-002-017"></a>

#### SA-002-017 — 배포한 CLI 패키지 단독으로는 도움말 통합 테스트를 컴파일할 수 없다

- **위치** `crates/cargo-msrv-floor/tests/cli.rs:97-103`
- **조건** 저장소 밖에 CLI 패키지만 풀어 tests/cli.rs를 컴파일한다.
- **영향** 패키지 사용자의 일반 설치에는 영향이 없지만 소스 패키지에서 통합 테스트를 실행하면 include_str! 입력을 찾지 못한다.
- **근거** tests/cli.rs 기준 ../../../AGENTS.md는 workspace 루트 파일이다. CLI 크레이트 디렉터리에는 해당 파일이 없다. 전체 저장소의 CI는 파일을 볼 수 있어 이 차이를 검출하지 못한다. 패키징이나 배포 파일 확인은 실행하지 않았다.
- **다음 검증** 패키지에 tests/cli.rs가 포함되는지 확인하고 workspace 밖에서 해당 통합 테스트를 컴파일한다.

## 반증한 가설

**SA-002-012 — --top 0에서 의존성 추정 안내가 사라진다는 가설**  
`crates/cargo-msrv-floor/src/main.rs:47-60,101-118,330-356`  
render는 표시할 행을 자르기 전에 전체 rows로 하한과 dependency_note를 만든다. explains_floor_set_by_dependencies도 top=0을 넘긴다.

## 검토 범위와 한계

프로젝트 읽기만 허용되어 Git 명령 없이 HEAD와 main ref를 읽었다. 인덱스 대비 변경 여부는 미확인. 루트 파일 및 .github, crates, docs의 52개 파일을 FullName 순으로 정렬해 '상대경로(슬래시) 소문자SHA256' 행을 LF로 연결한 UTF-8의 SHA256은 fa778851054be724ee8bc60ee2b99adb0aa87297095f6b917ef700c971b850d0. 감사 전후 HEAD와 이 해시가 일치했다.

첫 번째 검토 단위부터 마지막까지 미검토·차단 단위는 없다. Git 내부 기록과 .audit는 기준 및 이전 기록 확인에만 사용했다. target 산출물과 라이선스 전문은 결함 검토에서 제외했다. 검토 완료가 결함의 부재를 보장하지는 않는다.

- **루트 설정·Cargo.lock·패키지 manifest와 README·설계·계획**  
  기본 빌드의 하한, 추정치, 제외 범위, 패키지 버전·직접 의존성과 잠금 항목 및 배포 규칙을 대조했다. 전 범위에서 사용자 허용 범위에 따라 프로젝트 내부 정적 검토만 했다. 빌드·테스트, 이전 툴체인·cargo-msrv 비교, 외부 조회, 검색 인덱스 생성, Git 명령은 실행하지 않았다. 실제 플랫폼·Cargo 버전별 동작은 미검증이다.
- **lib.rs, project.rs 및 tests/project.rs**  
  패키지·가상 워크스페이스 선택, 소스 대상, edition, 잠금·경고 분기, host별 tree 그래프와 출처를 추적했다. SA-001-002의 기본 멤버 의존은 project.rs:220-223,297-301에서 선택 인자로 분리되고 tests/project.rs:392-424에 두 모드가 있다. 동명·동버전 다중 출처는 근거를 보류한다. SA-001-005의 명시적 poly → core rename은 수집되지만 실제 [lib] 이름과 접두사 예외는 별도로 검토했다.
- **relax.rs 및 tests/relax.rs**  
  상속·patch·path 치환, 멤버 복사, proc-macro와 빌드 정보, 목표 탐색의 종료·경계, 잠금 복귀 및 임시 디렉터리 실패 분기를 기존 fixture와 대조했다. 원본 변경 여부를 보는 테스트는 읽기만 했다.
- **walk.rs 및 tests/walk.rs**  
  모듈 파일·인라인·path 경계, 순환 방지, 파일 및 노드 속성, 테스트 제거, 별칭 수집, 패키지별 이름 전파를 대조했다. SA-001-001, 003, 004의 원래 예시는 각각 rustversion 탐지, 제거 노드 기록, 2015 루트 수집으로 처리된다. SA-001-010의 표현식 정리는 왼쪽 피연산자 추적을 유지한다.
- **rules.rs 및 tests/rules.rs, toolchains.rs, samples**  
  일곱 문법 규칙의 샘플·표·음성 사례, 별칭 및 glob, 중복·순환, trait 매크로, 접두 경로 선택을 추적했다. toolchains.rs의 무시된 이전 버전 비교는 실행하지 않았다.
- **CLI main.rs 및 tests/cli.rs**  
  Cargo 서브커맨드·기본값·도움말, 진단과 종료 상태, label·동률·경로·patch 표시 및 --top 경계를 CLI 테스트와 대조했다.
- **table-gen 소스·테스트·fixtures 및 msrv-floor-table 소스·표**  
  JSON 형식 61인 fixture 세 개의 re-export와 glob, 생성 스크립트·소스, 안정성·순환·버전 병합 및 표 포함 경로를 대조했다. 표 40,836개 블록에서 feature 214개와 API 40,622개의 키·버전 쌍을 읽어 대소문자 구분 중복 및 1.101.0 초과 여부를 확인했다. 해당 이상은 없고 prelude::v1 하위 경로도 없어 SA-001-006의 예시는 사라졌다. 개별 API의 실제 안정화 이력 전수 확인 및 재생성은 하지 않았다.
- **.github 스크립트와 CI·표 갱신·배포**  
  CI의 locked 검사, 표 변경 감지·버전 갱신·PR 흐름, index 헬퍼의 404 및 build metadata 처리, 태그·배포 순서와 재시도를 추적했다. SA-001-008의 정상적인 재시도는 index 반영 후 기존 버전을 검사한다. 네트워크·Actions·패키징을 실행하지 않아 외부 릴리스, 권한, action 버전, 게시 시점의 index 반영은 확인하지 않았다.

전체 상태와 근거는 [state.yaml](state.yaml)에 보존했다.
