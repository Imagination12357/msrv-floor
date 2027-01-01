# Sleuth Audit — msrv-floor — SA-004

- Status: Complete
- Baseline: `2b7b4b8` (`feat/0.2.0`), 작업 트리 깨끗함, 감사 중 변경 없음. 비교 기준은 `main` `cf481e0`이다.
- Scope: `cf481e0..2b7b4b8`의 변경과 `--check`가 새로 쓰는 `relax.rs` 경로. 그 밖의 기존 코드와 보류된 이전 결함은 제외했다.

## Summary

확정 2건이고 둘 다 Important다. 확정하지 못한 의심은 없고, 반증한 가설은 4건이다.

**두 건 모두 `--check --relax-deps`를 함께 쓸 때만 맞는 `rust-version`을 실패시킨다.** 기본 `--check`, `--no-deps`, `minimal`, 종료 코드, 닫힌 파이프 처리에서는 결함을 찾지 못했다.

001은 실제 크레이트 darling 0.20.11에서 재현되고 README가 권하는 조합이므로 0.2.0 배포 전에 고치는 편이 좋다. 002는 드물어서 미뤄도 된다. 기존 실행 방식을 망가뜨리는 결함은 없다.

보류된 SA-003-001, SA-003-002, SA-003-004처럼 코드 하한을 높이는 결함은 이제 `--check`에서 종료 코드 1로 나타난다. 조건이 매우 드물다는 판단은 그대로다.

## Findings

### SA-004-001 — --relax-deps가 dev-dependencies까지 함께 해석해, --check가 맞는 rust-version을 실패시킨다

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/relax.rs:164-188,237-267`, `crates/cargo-msrv-floor/src/main.rs:104-134`
- Conditions: dev-dependency가 일반 의존성과 공유하는 크레이트의 새 버전을 요구하고, 그 새 버전의 rust-version이 선언값보다 높은 프로젝트에서 --check --relax-deps를 실행한다.
- Failure and impact: 하한이 실제보다 높게 나오고 종료 코드가 1이 된다. README의 "Dev-dependencies do not count"와 다르다. README는 라이브러리에서 잠긴 버전 때문에 실패하면 바로 이 조합을 쓰라고 안내한다.
- Evidence: strip은 매니페스트에서 dev-dependencies를 지우지 않으므로 cargo generate-lockfile이 함께 해석한다. cargo tree의 --edges normal,build는 dev-dependency만 쓰는 패키지를 빼지만, 이미 올라간 공유 버전은 되돌리지 못한다. 실제 크레이트: darling 0.20.11은 1.56을 선언하는데 도구는 1.61(syn 2.0.106)이라며 종료 코드 1을 냈다. dev-dependencies만 지우면 syn 2.0.56이 골라져 하한 1.56으로 통과했고, 그 조합은 cargo +1.56.0 check에 성공했다. 로컬 레지스트리의 최소 예시에서도 dev-dependency가 있으면 1.90으로 실패하고 지우면 1.56으로 통과했다. 반론: 저장소 안에서는 Cargo.lock 하나에 dev-dependencies도 들어가고, 출력에 추정값이라는 안내가 붙는다. 하지만 도구가 정한 기준은 일반 빌드이고 종료 코드는 추정 여부를 구분하지 않는다. 빈도: 표본 115개에서 확정 1개. 도입: 해석 방식은 0.1.0에도 있었다. 0.2.0에서는 CI를 실패시키는 결과가 됐다.
- Relationships: SA-004-002

### SA-004-002 — --check --relax-deps가 선언한 버전에서 되는 조합을 시도하지 않고 실패로 끝낸다

- Severity / Confidence: Important / Confirmed
- Location: `crates/cargo-msrv-floor/src/relax.rs:21-67`, `crates/cargo-msrv-floor/src/main.rs:118`
- Conditions: 목표 버전을 올리면 오히려 필요한 버전이 높아지는 의존성 조합에서 --check --relax-deps를 실행한다. 예: a 1.0.0(1.56)은 아무 b나 받고, a 1.1.0(1.60)은 b 1.5.0(1.90)을 요구한다. 코드 하한은 1.31, 선언값은 1.58이다.
- Failure and impact: 선언값을 지원하는 조합이 있고 Cargo가 바로 찾는데도 하한을 1.90으로 보고 종료 코드 1을 낸다.
- Evidence: relax는 어떤 목표가 안 되면 그보다 낮은 목표도 안 된다고 보고 low를 올린다. check는 선언값을 relax에 넘기지 않는다. 로컬 레지스트리로 재현했다. 같은 프로젝트를 Cargo의 fallback 설정으로 잠그면 a 1.0.0과 b 1.0.0이 골라지고 --check가 통과했다. 반론: 설계 문서와 README는 더 낮은 조합을 놓칠 수 있다고 밝히고 출력에도 추정값이라고 나온다. 하지만 --check는 선언값 하나만 확인하면 되고, 그 답은 해석 한 번으로 얻을 수 있다. 빈도: 드물다. 표본 115개 중 Cargo가 선언값으로 잠근 결과는 통과하는데 도구만 실패한 경우는 없었다. 도입: 탐색 방식은 0.1.0에도 있었고, 선언값과 비교하는 기능은 f5811af에서 생겼다.
- Relationships: SA-004-001

## Disproven leads

- **SA-004-003** edition이 요구하는 버전보다 낮은 rust-version에서 1 대신 2로 끝난다는 가설: Cargo가 이 매니페스트 자체를 거부하므로 읽을 수 없는 프로젝트이고, 2가 문서와 맞다. 오류 문구에 이유가 나온다.
- **SA-004-004** rust-version 1.71을 의존성의 1.71.1보다 낮다고 잘못 판정한다는 가설: Cargo도 같은 경우에 1.71.1짜리 버전을 맞지 않는 것으로 보고 더 오래된 버전을 골랐다.
- **SA-004-005** 출력이 막히거나 닫힌 경우 패닉하거나 잘못된 종료 코드를 낸다는 가설: /dev/full에서 오류를 알리고 2로 끝났다. 닫힌 파이프는 기존 테스트가 2를 확인한다. stderr가 /dev/full이어도 --check의 종료 코드는 0이었다.
- **SA-004-006** virtual workspace에서 다른 멤버나 심볼릭 링크 경로가 비교를 섞는다는 가설: 각 멤버는 자기 코드 하한과 비교됐고, LazyLock을 쓰는 멤버의 1.80이 다른 멤버에 섞이지 않았다. 의존하는 멤버의 코드는 세지 않아 하한이 낮을 수 있으며, 이는 허용된 방향이다.

## Coverage and limitations

- main.rs: 옵션, 종료 코드, 출력, --check 흐름: 검토함. Linux에서 cargo-msrv-floor의 테스트가 통과했고 toolchains.rs의 1개는 무시 설정이라 실행하지 않았다. 통과 후 Cargo 1.101.0으로 clippy를 실행해 경고가 없었다. Rust 1.85.0으로 cargo check도 성공했다. table-gen 테스트와 Windows에서의 실행은 이번에 하지 않았다.
- report.rs: 분리된 리포트, minimal, check 문구: 검토함.
- project.rs, lib.rs: members, read_workspace, Dependencies: 검토함.
- relax.rs와 --check의 상호작용: 검토함. crates.io 크레이트 중 rust-version과 의존성이 있는 것에서 130개를 골라 제한 시간 안에 끝난 115개를 확인했다. --check --no-deps의 실패는 rust-ini 0.21.3 하나였고, 소스에 let-else가 있다. --check --relax-deps의 실패는 rust-ini, darling 0.20.11, stacker 0.1.25, idna_adapter 1.2.1이었다. darling은 거짓 실패로 확정했다. stacker와 idna_adapter는 선언한 버전을 지원하는 조합이 있는지 확인하지 못했다. 처음에 rustup의 동시 설치 때문에 실패한 5개는 다시 실행했다.
- README, CHANGELOG, Cargo.toml, 배포 절차: 검토함. release.yml의 awk 명령으로 0.2.0 변경 기록이 추출됐고 cargo package --no-verify가 성공했다. GitHub Actions, 실제 배포, README의 cargo-msrv 예시는 실행하지 않았다.

검토를 마쳤다는 것이 결함이 없다는 증명은 아니다.
