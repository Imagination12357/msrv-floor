# Sleuth Audit — msrv-floor — SA-005

- Status: Complete
- Baseline: `186b9e0` (`feat/0.3.0`), 작업 트리 깨끗함, 감사 중 변경 없음. 비교 기준은 `main` `9841760`(0.2.0)이다.
- Scope: `9841760..186b9e0`의 변경과 그 코드가 쓰는 경로. 0.2.0에도 있던 독립 결함과 보류된 이전 결함은 제외했다.

## Summary

확정 1건이고 Important다. 확정하지 못한 의심은 없고, 반증한 가설은 5건이다.

**실행 파일을 직접 부르고 프로젝트의 툴체인이 아직 설치되지 않았을 때만 생긴다.** README의 방법인 `cargo msrv-floor`에서는 재현되지 않았다. 대신 걸리면 깨진 툴체인이 남는다.

`lib.rs` 제거, 파일별 검사, `--check` 병렬 실행에서는 결함을 찾지 못했다. 확인한 범위에서 결과, 경고, 종료 코드는 0.2.0과 같았다.

## Findings

### SA-005-001 — 프로젝트의 툴체인이 아직 설치되지 않았을 때 실행 파일을 직접 부르면, cargo와 rustc가 동시에 자동 설치를 시작해 실패하고 툴체인이 깨진다

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/project.rs:56-58`, `crates/cargo-msrv-floor/src/main.rs:92`
- Conditions: cargo-msrv-floor msrv-floor로 직접 실행하고, CARGO와 RUSTUP_TOOLCHAIN이 없고, PATH의 cargo와 rustc가 rustup 프록시이며, rust-toolchain.toml 등이 가리키는 툴체인이 설치되지 않았고 자동 설치가 켜져 있다. --no-deps이면 생기지 않는다.
- Failure and impact: 종료 코드 2로 실패한다. 부분만 설치된 툴체인이 남아 다시 실행해도 대개 실패한다. 0.2.0은 같은 조건에서 성공한다.
- Evidence: Project::load는 rustc -vV 스레드를 띄운 직후 cargo metadata를 부른다. 프로세스 기록에서도 0.3.0은 둘이 겹쳤고 0.2.0은 cargo가 끝난 뒤 rustc를 불렀다. rustup 1.29.4와 별도 RUSTUP_HOME, 로컬 서버의 가짜 툴체인으로 8번씩 실행했다. 0.2.0은 8번 모두 성공했고 0.3.0은 7번 실패했다. 실패 뒤 재실행은 7번 중 6번 또 실패했다. 오류는 다운로드 파일 이름 변경 실패, detected conflict: 'bin\cargo.exe', 'cargo.exe' binary is not applicable이었다. 반론: README의 방법인 cargo msrv-floor는 바깥 cargo가 먼저 설치를 끝내므로 8번 모두 성공했다. --no-deps도 8번 모두 성공했다. 가짜 툴체인은 구성 요소가 약 8 MB라 실제 크기에서의 실패 비율은 다를 수 있다. rustup이 동시 설치를 막지 못하는 것이 바탕이지만, 이 도구가 0.3.0에서 그 조건을 새로 만든다. 도입: 0a72d25 (perf: run independent Cargo calls at the same time).

## Disproven leads

- **SA-005-002** 이름 가정을 마지막에 적용하면서 0.2.0과 다른 근거가 남거나 빠진다는 가설: 0.2.0에서도 is_std_crate가 거짓이면 그 경로의 결과는 항상 None이었으므로, 거친 가정이 하나라도 틀리면 버리는 것과 같다. 이런 이름을 섞은 무작위 패키지 3,370개의 출력이 0.2.0과 같았다. 가정 확인을 일부러 끈 변형은 82줄이 달라져 이 시험이 차이를 잡는 것도 확인했다. 로컬 레지스트리의 크레이트 1,153개도 --no-deps 출력, 경고, 종료 코드가 모두 같았다.
- **SA-005-003** 파일마다 span을 무효화해서 줄 번호가 틀리거나 패닉한다는 가설: 무효화는 다음 파일을 읽기 직전에 한다. 그 뒤에 남는 값은 문자열, 경로, 이미 계산한 줄 번호뿐이다. span 표는 스레드마다 따로라 병렬 분석끼리 영향을 주지 않는다. SA-005-002의 비교에서도 패닉이나 다른 줄 번호가 없었다.
- **SA-005-004** cargo tree --offline이나 공유한 조회 결과 때문에 의존성 결과나 경고가 달라진다는 가설: 두 호출 모두 --locked라 같은 잠금 파일을 쓰고, 이른 cargo tree의 실패는 metadata가 끝난 뒤 다시 확인한다. cargo metadata는 어느 멤버에서 불러도 workspace 전체를 읽고, cargo tree는 멤버별로 부른다. 잠금 파일 상태 3가지와 옵션, 환경을 조합한 66개 경우의 결과가 같았다. 차이는 임시 폴더 이름과 0.2.0에만 남는 Blocking 줄뿐이었다. Cargo.lock이 있는 크레이트 60개와 빈 CARGO_HOME에서의 첫 실행도 같았다.
- **SA-005-005** lib.rs 제거로 테스트, 배포, 표 생성이 깨진다는 가설: 지운 라이브러리를 부르는 곳이 저장소와 워크플로에 없다. 옮긴 테스트는 실행되고 통과했으며 0.2.0의 테스트가 빠지지 않았다. 패키지에 samples가 들어가 빌드된다. table-gen은 두 버전이 같은 표를 만들었다. 새 언어 기능 목록에 규칙이 있는 기능도 나오는 것은 설계 문서에 적힌 의도된 변경이다.
- **SA-005-006** --check를 병렬로 돌려 결과 순서, 경고 순서, 종료 코드가 흔들린다는 가설: 결과를 번호로 정렬한 뒤 한 스레드에서 출력한다. 멤버가 50개나 60개인 workspace 7개에서 stdout, stderr, 종료 코드가 0.2.0과 같았다.

## Coverage and limitations

- project.rs: Cargo 조회 공유, 동시 호출, --offline 재시도, host 스레드: 검토함. Linux와 macOS에서는 실행하지 않았다. 네트워크가 느리거나 끊긴 상태의 소요 시간도 재지 않았다.
- analysis.rs, main.rs: 멤버 병렬 분석, 결과와 경고 순서, 종료 코드: 검토함.
- walk.rs, rules.rs: 파일별 검사 후 버리기, 이름 가정의 사후 적용: 검토함.
- lib.rs 제거: 모듈 구조, 옮긴 테스트, table-gen, CI와 배포 절차: 검토함. Windows에서 cargo test(무시된 toolchains 테스트 포함), clippy, Rust 1.85.0 check, cargo package가 모두 성공했다. GitHub Actions와 실제 배포는 실행하지 않았다.
- README, CHANGELOG, 설계 문서: 검토함. README의 작은 빌드 설정으로 설치하면 5.27 MB가 2.47 MB가 됐다. --path 설치로 확인했고 crates.io 설치는 확인하지 않았다. CHANGELOG의 시간과 메모리 수치는 다시 재지 않았다.
- 제외: 0.2.0에도 있던 코드의 독립 결함, 이전 감사에서 보류한 항목, .audit, target.
- 이 감사를 마쳤다고 해서 결함이 없다는 뜻은 아니다.
