# msrv-floor 설계 문서

- 상태: 승인됨 (2026-12-30)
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
- 도구는 `msrv-floor-table = "0.1"`에 의존한다. 표는 빌드할 때 바이너리에 들어간다.
- 표 형식은 `0.1.x` 안에서 항목 추가만 허용한다. 호환이 깨지면 `0.2.0`으로 올린다.
- 도구는 모르는 항목을 무시한다.
- 이미 설치한 사용자는 `cargo install --force`를 해야 새 표를 받는다. `--locked` 설치는 잠긴 표를 쓴다.

## 5. 판정 규칙

하한은 확인된 모든 근거 중 가장 높은 버전이다.

| 근거 | 방법 |
|---|---|
| 문법 기능 | 도구에 작성한 감지 규칙 + 표의 버전 |
| `std`·`core`·`alloc` API | 명시된 경로와 `use`로 확인되는 경로만 |
| `edition` | `Cargo.toml` (workspace 상속 포함) |
| 의존성 `rust-version` | `cargo metadata` |

**[내 판단]** 하한을 잘못 높이지 않기 위한 규칙:

- `cfg`, `cfg_attr`가 붙은 코드는 건너뛰고, 건너뛴 개수를 출력한다. 플랫폼·feature 코드가 빠지므로 하한이 낮아질 수 있다.
- `#[test]`, `#[bench]`와 `#[tokio::test]`처럼 경로가 `test`나 `bench`로 끝나는 속성이 붙은 함수도 건너뛴다. 일반 빌드에 들어가지 않기 때문이다. `cfg` 코드가 아니므로 건너뛴 개수에는 넣지 않는다.
- trait이나 그 메서드에 내장 속성이 아닌 속성(예: `#[async_trait]`, `#[nougat::gat]`)이 있으면 trait의 `async fn`, 반환 위치 `impl Trait`, generic associated type을 판정하지 않는다. 외부 매크로가 코드를 바꿀 수 있다.
- 같은 이름의 로컬 정의나 import가 있으면 `std`로 보지 않는다.
- `lib`, `bin`, `build.rs`에서 `mod` 트리를 따라간 파일만 본다. `tests`, `examples`, `benches`는 제외한다.
- `Cargo.lock`이 있으면 `cargo metadata --locked`를 쓴다. 없으면 의존성 검사를 건너뛰고 알린다. 프로젝트 파일은 수정하지 않는다.
- 의존성은 기본 feature의 normal·build 의존성만 현재 호스트 기준으로 본다.
- 파싱할 수 없는 파일은 경고하고 계속한다.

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
- 버전이 높은 순으로 정렬한다.
- `--top <N>`으로 표시 개수를 정한다. 기본값은 10이다.
- 종료 코드: 분석 성공은 0, 프로젝트를 읽지 못하면 0이 아닌 값.
- 옵션은 `--manifest-path`(분석할 프로젝트의 `Cargo.toml` 경로, 기본은 현재 디렉터리에서 탐색)와 `--top` 두 개다.

## 7. 표 갱신 자동화

1. 매주 새 stable 릴리스를 확인한다.
2. 같은 버전의 `rust-src`를 `RUSTC_BOOTSTRAP=1 rustdoc`으로 JSON 문서로 만들고, `stability.since`에서 `core`·`alloc`·`std` API를 추출한다.
3. `compiler/rustc_feature/src/accepted.rs`에서 언어 기능 목록을 추출한다.
4. 테스트한다.
5. PR을 만든다. 감지 규칙이 없는 새 언어 기능은 PR 본문에 나열한다.
6. 사람이 머지하면 `msrv-floor-table`을 배포한다.

새 문법 감지 규칙은 수동으로 작성하며 도구 릴리스가 필요하다.

## 8. 검증 기준

- 감지 규칙마다 양성 샘플과 음성 샘플 테스트가 있다.
- 양성 샘플은 표의 버전에서 `cargo check`가 성공하고 직전 버전에서 실패한다.
- 오탐 사례(로컬 `LazyLock`, `cfg` 코드, 컴파일되지 않는 `.rs` 파일)가 하한을 올리지 않는다.
- 실제 크레이트 몇 개에서 결과가 `cargo-msrv` 값 이하이다.

## 9. 구현자 재량

파서 내부 구조, TOML 스키마, 출력 세부 형식, 도구 자체의 MSRV, CI의 배포 인증 방식.
