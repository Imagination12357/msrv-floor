# Sleuth Audit — msrv-floor — SA-003

- Status: Complete
- Baseline: `fbe723ba7a48e8b981af630e2c13ac75faf85984`, 작업 트리 깨끗함, 감사 중 변경 없음. 001, 002, 004의 수정 전 결과는 이전 버전을 실행하지 않고 diff로 판단했다.
- Scope: `e750a54..fbe723b`에서 바뀐 `walk.rs`, `rules.rs`, `project.rs`, `relax.rs`와 `.github/workflows`. 보류된 SA-001-007, SA-001-009, SA-002-013은 제외했다.

## Summary

확정 6건이다. Important 5건, Minor 1건이고 확정하지 못한 의심은 없다. 반증한 가설은 3건이다.

**흔한 코드에서 하한을 높이거나 첫 배포를 막는 결함은 찾지 못했다.** 거짓 하한 4건(001–004)은 모두 매우 드문 구성이 필요하다. crates.io 크레이트 267개를 골라 최신 버전에 rust-version이 있는 230개를 분석했다. 그중 229개에서 하한이 나왔다. Cargo.lock 없이 코드와 edition만 본 결과가 선언된 rust-version보다 높은 경우는 0개였다. 선언값이 실제 MSRV인지는 확인하지 않았다.

이번 수정으로 새로 생긴 결함은 두 건이다. 003은 0371719, 006은 58103a6에서 생겼다. 나머지는 수정이 덮지 못했거나 전부터 있던 문제다.

| ID | 영향 | 결과 | 빈도 | 이번 수정에서 생김 |
|---|---|---|---|---|
| 001 | Important | 하한이 높음 | 매우 드묾 | 아니요 |
| 002 | Important | 하한이 높음 | 매우 드묾 | 아니요 |
| 003 | Important | 하한이 높음 | 매우 드묾 | 예 |
| 006 | Important | 옛 표로 PR 생성 | 드묾 | 예 |
| 005 | Important | 명령이 끝나지 않음 | 드묾 | 아니요 |
| 004 | Minor | 하한이 1–2 버전 높음 | 매우 드묾 | 아니요 |

빈도는 필요한 조건을 보고 판단한 것이며 측정값이 아니다. 영향은 빈도와 별개로 매겼다.

## Findings

### SA-003-001 — glob이 가져올 수 있는 로컬 std·core를 찾을 때 함수 안의 모듈과 매크로가 만든 모듈을 빠뜨린다

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/walk.rs:109,155-167`, `crates/cargo-msrv-floor/src/rules.rs:163-165`
- Conditions: edition 2021에서 (a) #![no_std] 크레이트의 함수 본문에 mod shim { pub mod std { pub mod sync { pub struct LazyLock; } } } use shim::*; 를 두고 std::sync::LazyLock을 쓰거나, (b) 매크로가 만든 pub mod core { pub mod error { pub trait Error {} } }를 다른 모듈이 use crate::sh::*;로 가져와 impl core::error::Error for S {}를 쓴다.
- Failure and impact: 로컬 타입을 표준 API로 보고 (a) 1.80, (b) 1.81을 요구한다. 두 코드 모두 1.60에서 컴파일된다.
- Frequency: 매우 드물다. 로컬 모듈 이름이 std나 core이고, 그 모듈이 함수 안이나 매크로에 있으며, glob으로 가져와야 한다.
- Origin: SA-002-008을 고친 4a8dcfa가 덮지 못한 범위다. 수정 전에도 같은 결과였으므로 새로 생긴 오류는 아니다.
- Evidence: find_glob_crates는 파일의 항목과 인라인 모듈만 재귀로 보고 함수 본문과 매크로 호출은 보지 않는다. 임시 프로젝트 두 개에서 도구가 1.80과 1.81을 출력했고 cargo +1.60.0 check는 둘 다 성공했다.
- Relationships: SA-002-008

### SA-003-002 — edition 2015의 use가 크레이트 루트의 glob으로 들어온 로컬 core를 표준 크레이트로 본다

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/rules.rs:129-135,163-165`, `crates/cargo-msrv-floor/src/walk.rs:115-123`
- Conditions: edition 2015 루트에 mod imp { pub mod core { pub mod error { pub trait Error {} } } } pub use imp::*;를 두고 자식 모듈에서 use core::error::Error;를 쓴다.
- Failure and impact: use는 루트에서 시작하므로 로컬 trait을 가져오지만 도구는 1.81을 요구한다. 이 코드는 1.60에서 컴파일된다.
- Frequency: 매우 드물다. edition 2015이고 std·core·alloc이라는 이름의 모듈을 루트에서 glob으로 다시 내보내야 한다.
- Origin: SA-002-014를 고친 38f035d와 4a8dcfa 사이에 남은 범위다. 수정 전에도 같은 결과였다.
- Evidence: 루트에 직접 있는 이름은 renamed_crates로 전달되지만 루트의 glob 여부는 전달되지 않는다. glob_crates에 core가 들어가도 자식 모듈의 범위에 glob이 없으면 passed_glob이 거짓이라 쓰이지 않는다. 임시 프로젝트에서 도구가 1.81을 출력했고 cargo +1.60.0 check는 성공했다. #![no_std]를 붙인 변형은 루트의 실제 core가 glob보다 우선하므로 해당하지 않는다.
- Relationships: SA-002-014, SA-001-004

### SA-003-003 — 선택적이 아닌 의존성과 이름이 같은 feature를 켜진 것으로 보아 빌드하지 않는 바이너리를 분석한다

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/project.rs:207-226,229-238`
- Conditions: [features] default = ["dep/x"], dep = []이고 dep는 optional이 아닌 의존성이다. [[bin]]에 required-features = ["dep"]를 두고 그 파일에서만 std::sync::LazyLock을 쓴다.
- Failure and impact: cargo build가 만들지 않는 바이너리 때문에 하한이 1.56에서 1.80으로 오른다.
- Frequency: 매우 드물다. optional이 아닌 의존성과 자체 feature의 이름이 같고, 기본 feature가 그 의존성의 feature를 켜며, 그 이름을 required-features로 요구하는 바이너리가 있어야 한다.
- Origin: 0371719에서 새로 생겼다. 그 전에는 required-features가 있는 바이너리를 모두 제외했다.
- Evidence: default_features는 a/b를 보면 a가 optional인지 확인하지 않고 a feature도 켠다. 임시 프로젝트에서 Cargo 1.100.1과 1.60.0의 cargo build는 성공했지만 이 바이너리를 만들지 않았고, 도구는 그 파일을 근거로 1.80을 출력했다.
- Relationships: SA-002-002

### SA-003-006 — 남은 표 갱신 브랜치를 유지하면서 새로 만든 표를 버리고 옛 내용으로 PR을 만든다

- Severity / Confidence: Important / Confirmed
- Location: `.github/workflows/table.yml:98-122`
- Conditions: table-<버전> 브랜치를 push한 뒤 gh pr create가 실패한다. main에서 table-gen을 고친 다음 워크플로를 다시 실행한다.
- Failure and impact: 새 결과는 push되지 않고, PR에는 고치기 전 생성기로 만든 표가 들어간다. PR 본문의 언어 기능 목록은 새 결과라 브랜치 내용과 다를 수 있다. 그대로 머지하면 옛 표가 배포된다.
- Frequency: 드물다. PR 생성 실패와 재실행 사이에 생성기나 표 패키지가 main에서 바뀌어야 한다. 바뀌지 않았다면 두 결과가 같아 문제가 없다. PR 생성 실패 자체는 저장소 설정 "Allow GitHub Actions to create and approve pull requests"가 꺼져 있으면 발생한다.
- Origin: SA-002-016을 고친 58103a6에서 새로 생겼다. 그 전에는 강제 push로 새 결과를 올렸다.
- Evidence: 원격 브랜치가 있으면 push를 건너뛰고 차이를 비교하거나 알리지 않는다. 로컬 bare 저장소에서 이 단계의 git 명령을 같은 순서로 실행하니 새 표는 로컬에만 남고 원격 브랜치에는 옛 표가 있었다. GitHub Actions와 gh pr create는 실행하지 않았다.
- Relationships: SA-002-016

### SA-003-005 — --relax-deps 탐색이 rust-version이 하나도 없는 결과를 만나면 끝나지 않는다

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/relax.rs:39-61`
- Conditions: Cargo.lock의 하한이 코드 하한보다 높다. 코드 하한을 목표로 한 첫 해석에는 rust-version이 높은 의존성이 있고, 더 높은 목표의 해석에서는 쓰이는 의존성 모두에 rust-version이 없다. 재현에서는 cfg(windows) 의존성 a의 버전이 공용 의존성 b의 버전을 고정했다. a 1.0.0(1.56)은 b 1.1.0(1.90)을, a 1.1.0(1.60)은 rust-version이 없는 b 1.0.0을 요구한다.
- Failure and impact: 같은 목표로 Cargo를 계속 실행하며 명령이 끝나지 않는다. 결과를 잃고 사용자가 직접 중단해야 한다.
- Frequency: 드물다. --relax-deps를 줄 때만 해당한다. 다른 플랫폼용처럼 호스트에서 쓰이지 않는 의존성이 공용 의존성의 버전을 바꾸고, 낮아진 의존성 모두에 rust-version이 없어야 한다.
- Origin: 755e1d6 이전부터 있었다. 이전 탐색 루프로 되돌려 빌드해도 같은 입력에서 끝나지 않았다. 755e1d6이 이 루프를 다시 썼지만 조건은 그대로 남았다.
- Evidence: best가 비면 highest(&best)는 None이고 high는 limit으로 돌아간다. 해석은 성공했으므로 low도 오르지 않아 다음 목표가 같다. 로컬 레지스트리에서 8초 동안 66번 해석했고 첫 번째 뒤의 목표는 모두 1.73.18446744073709551615였다. b 1.0.0에 rust-version 1.57을 넣은 대조군은 3번 만에 1.57로 끝났다. 호스트는 x86_64 Linux였다.
- Relationships: SA-002-003

### SA-003-004 — core에 먼저 들어온 항목을 std와 같은 시점으로 보아 하한이 한두 버전 높다

- Severity / Confidence: Minor / Confirmed
- Location: `crates/cargo-msrv-floor/src/rules.rs:57-58,369-374`
- Conditions: 항상 켜진 조건으로 core를 std 대신 쓴다. 예: #[cfg(all())] use core as std; 뒤의 std::range::RangeInclusive, 또는 바깥의 use std::fmt; 안쪽에서 #[cfg(all())] use core::fmt;를 쓴 뒤의 fmt::NumBuffer.
- Failure and impact: 각각 1.95 대신 1.96, 1.98 대신 1.100을 요구한다.
- Frequency: 매우 드물다. 표에서 std가 core보다 늦은 경로는 30개다. 1.38보다 새로운 것은 core::range와 core::fmt::NumBuffer 둘뿐이다. 조건이 꺼진 빌드에서는 std의 버전이 맞으므로 항상 켜진 조건에서만 오류다.
- Origin: a9d5fba의 is_same_item이 의존하는 전제다. 두 예시의 출력은 수정 전 코드에서도 같으므로 새로 생긴 오류는 아니다.
- Evidence: "core나 alloc의 모든 항목은 std에 늦지 않게 들어왔다"는 주석의 전제가 표와 다르다. 표를 전부 비교해 std가 늦은 경로 30개를 찾았다. 첫 예시는 cargo +1.95.0 check, 두 번째 예시는 cargo +1.98.0 check에 성공했고 도구는 1.96과 1.100을 출력했다.
- Relationships: SA-002-007

## Disproven leads

- **SA-003-007 — links를 유지하면서 완화 해석이 새로 실패한다는 가설** (`crates/cargo-msrv-floor/src/relax.rs:232-246`): links 충돌로 실패하고 Cargo.lock 값으로 돌아간다. 하지만 links를 뺀 대조군도 같은 이름과 버전의 패키지 충돌로 실패하므로 db03fe7이 만든 차이가 아니다. 두 경우 모두 경고가 나온다.
- **SA-003-008 — patch에 u64 최댓값을 넣은 목표를 이전 Cargo가 거부한다는 가설** (`crates/cargo-msrv-floor/src/relax.rs:40-42`): 로컬 레지스트리에서 Cargo 1.84.0, 1.95.0 모두 1.70.1을 찾았다. 1.100.1에서는 저장소의 finds_patch_versions 테스트가 통과했다.
- **SA-003-009 — 건너뛴 항목과 이름이 같은 항목이 남아 있으면 잘못 판정한다는 가설** (`crates/cargo-msrv-floor/src/rules.rs:434-451`): 남은 use가 std로 풀리지 않으면 판정하지 않는다. std로 풀리는 경우에도 함수나 매크로 경로 뒤에 이어지는 항목은 표에 없고, 그 경로 자체는 use에서 이미 근거로 보고된다. 정적 분석으로만 확인했다.

## Coverage and limitations

- **walk.rs의 변경**: 파일·모듈·블록별 제거 항목 기록, 중괄호 위치 키, 파일 단위 cfg_attr, rustversion 이름, glob 후보 수집을 추적했다. 전 범위에서 e750a54..fbe723b의 변경과 그 변경이 닿는 경로만 봤다. 기존 테스트 81개가 임시 복사본에서 통과했고 1개(toolchains.rs)는 무시 설정이라 실행하지 않았다. table-gen 테스트와 clippy는 실행하지 않았다.
- **rules.rs의 변경**: 건너뛴 이름의 범위별 해석, 별칭 연쇄, 겹친 블록, 클로저, 배열 길이, static 초기화, edition 2015 use, 반환 위치 impl Trait을 검토했다. a9d5fba에 맞춘 추가 입력 7개에서 거짓 하한이 없었다.
- **project.rs의 변경**: 기본 feature 계산, required-features, 의존성의 코드상 이름, rustversion 이름 변경, 표준 라이브러리용 크레이트 예외를 검토했다.
- **relax.rs의 변경**: 목표 선택, 패치 경계, 상한과 하한 갱신, 종료 조건, links와 빌드 스크립트 유지를 검토했다.
- **.github/workflows의 변경**: 설명 일치 검사, 배포 경로 필터, 남은 브랜치 처리를 검토했다. ci.yml의 설명 검사 명령은 임시 복사본에서 통과했다. GitHub Actions, 실제 배포, gh 명령은 실행하지 않아 권한과 외부 서비스 동작은 미검증이다.
- **실행 환경**: 사용자 PC가 아닌 임시 Linux 컨테이너에서 Rust 1.100.1로 빌드하고 실행했다. 비교용으로 1.37, 1.60, 1.74, 1.84, 1.95, 1.98을 그 컨테이너에 설치했다. Windows에서는 실행하지 않았다.
- 검토 완료가 결함이 없음을 보장하지는 않는다. 전체 상태는 [state.yaml](state.yaml)에 있다.
