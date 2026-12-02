# subtitle_qc 2.0.0 위임 인수서 (2026-11-30)

## 목표
`ai/subtitle_qc`(파이썬 1.0.3)를 Rust + Tauri + Svelte 2.0.0으로 재작성. **구현과 검증은 끝났고, 남은 것은 아래 체크리스트.**

- worktree: `C:\Users\HG_maison\Documents\contextup-apps\.claude\worktrees\subtitle-qc-rust-05f504`
- 브랜치: `claude/subtitle-qc-rust-05f504` (트리 깨끗함, push·merge 안 함, wip 없음)
- 소유자에게는 한국어로 보고. 규칙: `agent-docs/native-apps.md`("회의록 AI" 절 포함).

## 결정 사항
- **소유자는 tiny q5_1(약 31 MB) 외의 다운로드를 하나도 승인하지 않았다** (faster-whisper, ggml small, turbo 모두 거절). tiny와 이 PC에 이미 있는 파일만 쓴다.
- 1.0.3과의 품질 비교는 이번에 하지 않는다. 보고서에 "미확인"으로 적는다.
- 기본 모델은 근거 없이 정하지 않는다. 앱에서 고른 모델을 첫 사용 때 받고, 보고서에 후보와 이유를 적는다.
- 배포는 CPU 전용. CUDA DLL은 넣지 않는다. Cohere 백엔드(로컬 transformers, 키 없음, 시간 정보 없음)는 제거했다.
- `ai/_engine`은 `marigold_pbr` 때문에 유지. 내 브랜치만 커밋, push·`main` 병합 금지.

## 스파이크 결과 (끝남)
whisper-rs 0.16, MSVC에서 CPU·CUDA 12.8·Vulkan 모두 빌드 성공. tiny q5_1, Windows TTS 클립 en 56초 / ko 63초.

| | en / ko 처리 | exe | 추가 파일·조건 |
|---|---|---|---|
| CPU(배포, 5900X) | 1.7초 / 2.4초 | 앱 6.5 MB, zip 3.0 MB | 없음. AVX2 |
| CUDA(RTX 4070 Ti S) | 1.0초 / 1.5초 | 시험 CLI 45 MB(arch 89만) | cublas·cublasLt·cudart 약 770 MB를 load-time에 요구. 없으면 CPU 전용 PC에서도 안 뜸 |
| Vulkan | 0.85초 / 1~2초, 첫 실행 약 30초 | 시험 CLI 54.5 MB | 드라이버의 `vulkan-1.dll`만. 빌드에 Vulkan SDK와 짧은 경로(260자) 필요 |

- tiny 정확도: en WER 0.9%, ko WER 22.4% / CER 7.6%. 자막 끝 시각 en 평균 +0.81초(최대 1.03), ko 평균 +0.04초(최악 −3.99, 긴 무음 앞).
- GPU 시간은 tiny만 쟀다. 권장: CPU 유지, GPU가 필요하면 Vulkan 선택 빌드.

## 완료·검증
커밋: `106aed8`(재작성), `160c23f`, `8cdbb37`, `4387a64`(E2E에서 찾은 수정), `0c4e4b6`(시험 도구 `rust/apps/subtitle_qc/e2e/`).

`4387a64` 기준 통과: `cargo test --workspace` 162개, `--features asr` 테스트, 실제 whisper 받아쓰기·취소, validate 0건, `--check-only`, 테마 검사,
zip에서 푼 exe E2E 19단계×6(ko/en), 모델 다운로드 취소, 창 닫을 때 편집 저장, 창 캡처 ko/en, exe에 MSVC 런타임 DLL 의존 없음.
전체 `./rust/build.ps1`(5개 앱)은 `8cdbb37` 트리에서 통과, 이후엔 `-App subtitle_qc`만 다시 빌드. `0c4e4b6`은 도구 파일만 추가
(그중 `make-media.ps1`은 이번에 새로 정리한 것이라 **실행해 보지 않았다**).

**확인 못 함:** small 이상 모델의 품질·속도, 1.0.3 비교, 실제 사람 목소리, GitHub CI, CUDA 전체 arch 크기, 탐색기 끌어 놓기,
실제 허브 설치·우클릭, AVX2 없는 CPU, 받아쓰기 도중 창 닫기.

## 남은 일 (순서대로)
1. **기본 모델 선택 제거 (아직 손대지 않음).** 지금은 `small`이 미리 선택된다(1.0.3 기본값을 따른 것). 처음에 사용자가 고르게 한다:
   - `src-tauri/src/session.rs` `Options::default().model` → `""` (settings.rs가 이것을 씀)
   - `src-tauri/src/models.rs` `DEFAULT_MODEL` 제거. `main.rs` `self_test`와 카탈로그 테스트가 쓰고 있음
   - `workspace.rs`: 빈 모델은 새 오류 `no_model`. `Options::default()`를 쓰는 테스트(무음, 실패)는 `model: "tiny"` 지정
   - `src/App.svelte`: 초기값 `model: 'small'` → `''`, select에 안내 항목, 고르기 전 `자막 생성` 비활성
   - `src/strings.ts`: `Small (default)/(기본)` 라벨 수정, 안내 문구와 `no_model` 추가. `ai/subtitle_qc/manual.md` 모델 표의 "기본값" 수정
2. 아래 명령으로 다시 검증하고 커밋.
3. 소유자 보고(한국어)에 추가:
   - **1.0.3 비교: 미확인.** 나중에 하려면: 임시 venv의 `faster-whisper`(ctranslate2·av·onnxruntime 등, 약 100 MB 추정), `ggml-small-q5_1.bin` 190,085,487 B(190 MB),
     선택으로 `ggml-large-v3-turbo-q5_0.bin` 574,041,195 B(574 MB). 1.0.3 쪽 CT2 small은 HF 캐시에 이미 있음(model.bin 484 MB, 동작 여부 미확인).
   - **기본 모델 후보:** ① small: 1.0.3의 기본값이라 변화가 가장 적고 190 MB. ggml 품질·속도는 미측정. ② large-v3-turbo q5_0: 한국어 정확도용 후보,
     574 MB, CPU 속도 미측정(크게 느릴 것으로 예상). tiny는 후보 아님(ko WER 22.4% 실측).
4. 병합(상위 세션): `rust/Cargo.toml` members, 두 lock 파일, `market.json`, 문서, 새 파일 `rust/.cargo/config.toml`.

## 파일과 명령
- 코드: `rust/apps/subtitle_qc/` (`src-tauri/src/`: asr, media, models, document, session, workspace, export, ollama, main), 마켓 폴더 `ai/subtitle_qc/`.
- 시험 도구: `rust/apps/subtitle_qc/e2e/README.md`.
- cargo는 `%USERPROFILE%\.cargo\bin`에 있고 PATH에 없다. cargo는 `rust/` 안에서 실행한다.
```powershell
cd rust; cargo test --workspace; cargo test -p subtitle_qc --features asr
# 실제 whisper: SUBTITLE_QC_MODELS=<ggml-tiny-q5_1.bin 폴더> SUBTITLE_QC_MEDIA=<말소리 wav>
cargo test -p subtitle_qc --features asr real_whisper -- --ignored
cd ..; ./rust/build.ps1 -App subtitle_qc
python .github/scripts/validate_apps.py; python .github/scripts/package_apps.py; python .github/scripts/package_apps.py --check-only
python dev-tools/check-gui-theme-contract.py
```

## 위험
- 시스템 환경 변수 `CL`(cl.exe 경로)이 C/C++ 빌드를 깨뜨린다. `rust/.cargo/config.toml`이 빌드 때만 비운다.
- 그 파일의 CMake 값을 바꾸면 `cargo clean -p whisper-rs-sys`(릴리스는 `--release`)가 필요하다.
- whisper를 `asr` 기능 밖으로 꺼내면 `PATH`가 길어져 `local_servers` 테스트가 CI에서 실패한다.
- CDP 시험: 디버그 포트 0, 임시 `WEBVIEW2_USER_DATA_FOLDER`, 포커스 에뮬레이션(도구에 반영됨).

## 소유자에게 물을 것
1. GPU: CPU만 유지 / Vulkan 선택 빌드 추가.
2. 기본 모델(위 후보). 품질 근거가 필요하면 다운로드를 다시 승인해야 한다.
3. 시스템 변수 `CL` 삭제 여부.
4. `marigold_pbr`: 다음 zip은 버전 변경 없이 내용이 달라진다(`faster-whisper`·`librosa` 줄과 자막 엔진 파일 제거). 버전을 올릴지.
5. `ai/_engine/features/ai/ollama.py`, `standalone/ollama_vision.py`(쓰이지 않는 옛 코드로 보임) 정리 여부.
