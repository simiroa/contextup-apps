# subtitle_qc 2.0.0 (Rust + Tauri, whisper.cpp) — 인수 노트 (2026-11-30)

브랜치 `claude/subtitle-qc-rust-05f504` (push·merge 안 함).
커밋: `106aed8`(재작성), `160c23f`, `8cdbb37`, `4387a64`(E2E에서 찾은 수정).

## 병합할 때 볼 것
- `rust/Cargo.toml`: members에 `apps/subtitle_qc/src-tauri` 한 줄.
- `rust/Cargo.lock`, `rust/pnpm-lock.yaml`: cargo/pnpm이 갱신(기존 패키지 버전 변경 없음).
- **새 공유 파일 `rust/.cargo/config.toml`** (작업 지시에 없던 파일). whisper.cpp용 CMake 설정(`GGML_NATIVE=OFF`, `/O2`, `/MT`)과
  `CL=""`(force). env는 모든 빌드 스크립트에 전달되지만 `GGML_*`/`CMAKE_*`를 CMake 정의로 바꾸는 것은 whisper-rs-sys뿐.
  다른 브랜치가 같은 파일을 만들면 `[env]`를 합칠 것.
- `market.json` subtitle_qc 항목, `ai/requirements.txt`(`faster-whisper`, `librosa` 삭제), 문서의 subtitle_qc 줄
  (`APP_TEST_LIST.md`, `agent-docs/{native-apps,app-placement,app-overview,gui-runtime-status,new-app-guidelines}.md`,
  `agent-docs/templates/README.md`). gui-runtime-status의 앱 개수 문장은 다른 2차 앱과 충돌할 수 있음.
- **marigold_pbr:** 다음 zip은 버전 변경 없이 내용이 바뀜(합쳐진 requirements에서 두 줄 삭제, `_engine`에서 subtitle 파일 삭제).
  설치된 2.1.3은 그대로. 올릴지는 소유자 결정.

## 다른 Rust 세션에 알릴 것
1. 이 PC의 **시스템 환경 변수 `CL`**(Machine, cl.exe 경로)이 모든 C/C++ 컴파일을 깨뜨림. `config.toml`은 빌드 때만 비움. 근본 해결은 변수 삭제(소유자).
2. **`cargo test --workspace`와 네이티브 의존성:** 빌드 스크립트가 링크 검색 경로를 많이 추가하면 cargo가 모든 테스트의 PATH에 붙임.
   8191자를 넘으면 `local_servers`의 `a_started_tree_...`가 "ping did not appear"로 실패(재현 확인).
   subtitle_qc는 whisper를 `asr` 기능 뒤에 두고 `tauri.conf.json build.features`로 켜서 피함.
3. cmake-rs(Windows)는 CMake 릴리스 플래그를 `/O2` 없는 것으로 덮어씀.
4. CDP 시험: 고정 포트는 Windows 예약 범위에 걸릴 수 있음(port 0 + DevToolsActivePort), `WEBVIEW2_USER_DATA_FOLDER`는 임시 폴더,
   창에 포커스가 없으면 blur 이벤트가 안 옴(`Emulation.setFocusEmulationEnabled`).

## 상태
**확인함** (최종 커밋 기준, 괄호는 그 이전 시점)
- `cargo test --workspace` 162개 통과, `cargo test -p subtitle_qc --features asr`, 실제 whisper(tiny) 받아쓰기·취소 테스트.
- `CL`이 설정된 셸에서 `./rust/build.ps1` 전체 5개 앱(8cdbb37까지의 트리; 이후 변경은 이 앱뿐이고 `-App subtitle_qc`로 다시 빌드).
- validate_apps 0 findings, package_apps → `dist/subtitle_qc.zip`(3.0 MB), `--check-only`, 테마 검사.
- zip에서 푼 exe: E2E 19단계 × 6회(ko/en 번갈아) 전부 통과, 모델 다운로드 취소·재시도, 창 닫을 때 편집 저장, 창 캡처 ko/en.
- exe import: MSVC 런타임·CUDA·Vulkan DLL 없음(UCRT API set은 Windows 10 포함).

**확인 못 함**
- small/medium/large-v3-turbo의 품질·속도(다운로드 승인 요청에 답이 없었음), faster-whisper와의 비교.
- CUDA 전체 아키텍처 exe 크기(RTX 40 한 세대만 빌드).
- 탐색기에서 끌어 놓기, 실제 허브 설치와 우클릭 실행, AVX2 없는 CPU.

## GPU 빌드 (배포 안 함)
`agent-docs/native-apps.md`의 "회의록 AI" 절.
