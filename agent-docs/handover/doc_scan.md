# 위임 지시서: doc_scan 2.0.0 (이 대화를 보지 않은 에이전트용)

## 목표
`document/doc_scan`(파이썬 1.0.3)을 Rust + Tauri + Svelte 2.0.0으로 다시 작성. 사용자 기능 전부 유지, 파이썬 버그는 고침. **구현·검증·커밋 완료.** 남은 것은 병합과 실사용 확인뿐.

## 위치
- 브랜치 `refs/heads/claude/doc-scan-rust-7c4241` (base `main` 0b51056). 워크트리 `Documents\contextup-apps\.claude\worktrees\doc-scan-rust-7c4241`. 작업 트리 깨끗함, 푸시·병합 안 함.
- 커밋: `59cb658` 본체, `7f836d4` 창 위치 복원 실패 시에도 창 표시. wip 커밋 없음.
- 소스 `rust/apps/doc_scan/`(`src/` 화면, `src-tauri/src/{session,window,main}.rs`, `src-tauri/src/imaging/`), 마켓 폴더 `document/doc_scan/`.
- 읽을 것: `AGENTS.md`, `agent-docs/native-apps.md`(끝의 Document Scanner 절), 같은 폴더의 `wave2-doc_scan.md`(공유 파일 변경·병합 힌트·시험 도구 사용법), `doc_scan-tools/`.

## 정한 것 (다시 논의하지 말 것)
- 화면은 2400px JPEG 사본으로 편집, 원본 해상도는 저장할 때만. 화면이 원본 파일을 직접 읽지 않음(EXIF 좌표 어긋남).
- 회전은 픽셀이 아니라 모서리 좌표를 바꿈. 서명 위치·혼합식은 TS와 Rust가 같아야 함.
- 저장은 저장 창(기본 `<원본>_scanned.png`), 필터는 흑백뿐(1.0.3과 같음).
- 추가함: 편집 화면 확대·이동, 끌 때 돋보기, 서명 빼기. 창 위치는 `CTX_APP_DATA_DIR/window.json`.
- `rust/web-shell`·`tokens.css`·패키징·CI는 바꾸지 않음.

## 확인된 것 (`7f836d4` 트리)
- `cargo test --workspace` 154 통과(6 ignored), `cargo clippy -p doc_scan --all-targets` 경고 0.
- `./rust/build.ps1` 전체 + 자가 테스트, `validate_apps.py` 0/0, `check-gui-theme-contract.py` 0, `package_apps.py` + `--check-only`.
- `dist/doc_scan.zip`을 푼 exe의 CDP 시험 ko 18/18, en 18/18, 창 캡처 ko/en.
- 합성 사진 검출(네 모서리 1% 이내): 조정에 안 쓴 60장 1.0.3 29 → 2.0 54.

## 남은 일 (순서대로)
1. [ ] 세 wave 2 브랜치 병합(담당: 상위 세션, 소유자 승인 범위 안에서). 충돌 해결은 `wave2-doc_scan.md` "병합 때 겹칠 곳". lock은 `pnpm install` + `cargo build`로 다시 생성.
2. [ ] 병합본에서(저장소 루트, PowerShell):
   `cd rust; cargo test --workspace; cd ..` → `./rust/build.ps1` → `python .github/scripts/validate_apps.py` → `python dev-tools/check-gui-theme-contract.py` → `python .github/scripts/package_apps.py` → `... --check-only`
   (cargo는 PATH에 없음: `%USERPROFILE%\.cargo\bin`. `PYTHONUTF8=1` 권장.)
3. [ ] zip 시험 재실행: `node doc_scan-tools/e2e/e2e.mjs <zip 푼 폴더> <임시 작업 폴더> <사진 폴더> ko 9461` (en 9471). 사진은 `python doc_scan-tools/make_photos.py <사진 폴더>`. 작업 폴더는 지우고 다시 만듦.
4. [ ] 소유자: 실제 휴대폰 문서 사진 몇 장으로 검출 확인.
5. [ ] 실제 허브 설치 확인(우클릭 실행, 파일 창, 폴더 열기, 탐색기 끌어 놓기).

## 위험
- 검출 상수는 합성 사진에만 맞춤. 약함: 한 변이 바닥과 같은 밝기, 가려진 모서리, 강한 그림자(143장 중 2장은 1.0.3만 맞힘), 진한 머리띠 일부, 좁은 영수증 일부. 상수를 고치면 `detect_photos`(ignored 테스트)로 세 묶음을 모두 다시 잴 것.
- 확인 안 함: 실제 사진, 실제 허브, OS 파일 창·탐색기·OS 끌어 놓기, 다중 모니터·배율 복원, CI. 여러 파일 우클릭 시 창이 같은 자리에 겹칠 것으로 보임.
- CDP 시험 포트가 Windows 예약 범위(11-30에 9290–9389)에 들면 포트만 안 열림.
- 시험은 파일 창·탐색기를 `window.fetch`에서 대신 답함. 이 대체를 확인하기 전에는 버튼을 누르지 말 것.

## 소유자에게 물을 것
1. 흑백 외 보정 필터(흑백 문서·색 보정)를 넣을지. (현재: 넣지 않음)
2. 비스듬한 사진의 가로세로 비율 보정을 넣을지. (현재: 1.0.3과 같은 계산)
