# 네이티브 앱 (Rust + Tauri)

파이썬 생태계가 필요 없는 마켓 앱은 Rust + Tauri로 만든다(2026-11-30 결정, 판정 기준은 `app-placement.md`). 화면은 Svelte, 실제 작업은 Rust가 한다. 첫 앱은 `utilities/youtube_downloader`이다.

## 구조

```
rust/
  Cargo.toml          Cargo 워크스페이스 (앱마다 src-tauri를 멤버로 추가)
  package.json        pnpm 워크스페이스 루트 (pnpm-workspace.yaml)
  build.ps1           모든 앱(또는 -App 이름)을 빌드하고 exe 자가 테스트
  crates/ctx-app/     허브 계약: 환경 변수, 데이터 폴더, Externals, CTXLOG1 로그, 숨은 자식 프로세스
  web-shell/          허브 모양: tokens.css와 공용 Svelte 부품
  apps/<app_id>/      Svelte 화면 (src/) + Tauri 본체 (src-tauri/)
<category>/<app_id>/  마켓 폴더: manifest.json, manual.md, icon.png/ico (main.py 없음)
```

마켓 폴더는 파이썬 앱과 같은 자리에 있고, 소스만 `rust/`에 있다. `package_apps.py`와 `validate_apps.py`는 `rust/`를 카테고리로 보지 않는다.

## 매니페스트

```json
"native_build": { "exe": "rust/target/release/<app_id>.exe" },
"execution": { "entry_point": "${APP_ROOT}/<app_id>.exe", "single_instance": false, "self_test": true },
"ui": { "enabled": true, "framework": "tauri" }
```

- 허브는 `entry_point`가 `.exe`로 끝나면 venv 없이 바로 실행한다.
- `package_apps.py`는 마켓 폴더(요구 사항 파일 제외)와 `native_build.exe`를 zip 루트에 넣는다. exe가 없으면 실패한다.
- `runtime.python_version`, `requirements.txt`, `ui.shared_theme`은 두지 않는다.

## 허브 계약에서 exe 앱이 지켜야 할 것

조사 근거는 허브 `ProcessRunner*.cs`, `AppLaunchContext.cs`, `SystemAppLogProtocol.cs`.

- **앱 폴더에 쓰지 않는다.** 앱 폴더는 업데이트마다 새로 만드는 복사본이다. 설정과 데이터는 `HubEnv::data_dir()`(허브가 주는 `CTX_APP_DATA_DIR`, 없으면 `%LOCALAPPDATA%\ContextUp\app_data\<id>`)에 둔다.
- **외부 도구는 `HubEnv::externals_dir()`에 둔다**(`<CTX_ROOT>\Externals`). 받을 때 공개된 SHA-256으로 검증하고, 실패하면 임시 파일을 남기지 않는다.
- **로그는 `ctx_app::init_logging` 후 `log::info!` 등으로 쓴다.** 허브가 `CTX_LOG_SINK=host-stderr-json-v1`을 주면 `CTXLOG1` JSON 줄로 나간다. 그냥 stderr에 쓴 줄은 허브가 모두 ERROR로 기록한다.
- **자가 테스트:** 허브는 지금 exe 앱의 설치 자가 테스트를 돌리지 않는다. 그래도 `CTX_SELF_TEST=1`이면 창을 열지 않고 0으로 끝나게 한다. `build.ps1`과 CI가 이것으로 exe를 확인한다.
- **`single_instance`는 `false`로 둔다.** `true`면 허브가 두 번째 실행을 파일 인자와 함께 버린다. 하나만 떠야 하는 앱은 Tauri single-instance 플러그인으로 앱이 직접 인자를 넘겨받는다.
- **자식 프로세스는 `ctx_app::hidden_command`로 띄운다.** 콘솔 창이 뜨지 않고, 허브의 파이썬 환경 변수가 빠진다.
- **언어와 테마:** `CTX_LANG`(예: `ko`)으로 화면 문구를 고른다. `CTX_THEME`은 지금 다크만 지원한다.

## 화면 (web-shell)

- `tokens.css`의 색과 크기는 허브 WPF 다크 테마, Qt 셸(`theme_palette.py`, `theme_metrics.py`)과 같은 값이다. 바꿀 때는 허브 쪽을 먼저 바꾼다.
- 부품: `AppFrame`(제목줄, 매뉴얼, 바닥줄), `Button`, `Section`, `Field`, `Select`, `Checkbox`, `ProgressBar`, `Well`, `OutputButton`, `Icon`, `ManualDialog`, `FileList`(+/− 버튼과 끌어 놓기가 있는 파일 목록).
- 창은 시스템 틀 없이 뜬다(`decorations: false`). 제목줄 드래그, 최소화·최대화·닫기는 `AppFrame`이 처리한다.
- 매뉴얼은 exe 옆의 `manual.md`를 `ctx_app::manual_text`로 읽어 보여 준다(zip에 함께 들어간다).

## 새 앱 추가

1. `rust/apps/<app_id>/`를 youtube_downloader를 본떠 만든다(`package.json`, `vite.config.js`, `src/`, `src-tauri/`).
2. `rust/Cargo.toml`의 `members`에 `apps/<app_id>/src-tauri`를 넣는다.
3. 마켓 폴더 `<category>/<app_id>/`에 매니페스트(위 형식), `manual.md`, 아이콘을 둔다. Tauri 아이콘은 `src-tauri/icons/icon.ico`.
4. `./rust/build.ps1 -App <app_id>`로 빌드하고 자가 테스트까지 통과시킨다.
5. `python .github/scripts/validate_apps.py`와 `python .github/scripts/package_apps.py`로 zip을 만들어 본다.

## 개발과 시험

- 화면을 고치며 볼 때: `rust/apps/<app_id>`에서 `pnpm tauri dev`.
- 테스트: `rust`에서 `cargo test --workspace`.
- 허브 없이 실행한 exe는 데이터와 Externals를 `%LOCALAPPDATA%\ContextUp` 아래에 만든다. 허브 체크아웃의 Externals를 쓰려면 `CTX_ROOT`를 허브 폴더로 지정해 실행한다.
- PATH에 cargo가 없으면 `build.ps1`이 `%USERPROFILE%\.cargo\bin`을 앞에 붙인다.
- 창을 눈으로 확인할 때: `dev-tools/capture-native-window.ps1 -Exe <exe> -Out <png> -Env @{...}`. 허브와 같은 환경 변수로 띄우고 창을 PNG로 저장한다(WebView2 내용 포함, 화면 배율 보정).
- 실제 yt-dlp를 쓰는 youtube_downloader 테스트는 `#[ignore]`로 빠져 있다: `CTX_ROOT=<허브 폴더> cargo test -- --include-ignored`.

## CI

- `market-release.yml`: `native` 작업이 Windows에서 테스트·빌드·자가 테스트 후 exe를 넘기고, ubuntu `release` 작업이 그것을 받아 zip을 만든다.
- `native-check.yml`: `rust/`를 바꾸는 PR에서 같은 테스트와 빌드를 돌린다.

## 회의록 AI (`ai/subtitle_qc`, 2.0.0)

- 받아쓰기는 whisper.cpp(`whisper-rs` 0.16, 정적 링크)다. torch·faster-whisper는 쓰지 않는다. 모델은 `ggerganov/whisper.cpp`의 ggml 파일이고, `src-tauri/src/models.rs`에 리비전·크기·SHA-256을 고정했다. 처음 쓸 때 `CTX_MODEL_CACHE_DIR/whisper.cpp`에 받는다.
- 창과 무관한 서비스는 라이브러리 크레이트 `subtitle_qc_core`에 있고 `main.rs` 명령은 전달자다. 세션 파일(`<이름>.subtitle_qc_session.json`)은 파이썬 1.0.3 형식 그대로 읽고 쓴다.
- 웹 화면이 못 여는 컨테이너(mkv, avi, mov 등)는 ffmpeg으로 `data_dir/cache/previews/`에 미리보기를 만든다. 원본·미리보기는 asset 프로토콜로 보여 주며, 목록에 연 파일만 허용한다.
- **빌드 설정 `rust/.cargo/config.toml`** (whisper.cpp용):
  - `GGML_NATIVE=OFF`: 빌드 PC에 맞춰 최적화하지 않는다. 기준은 AVX2+FMA+F16C+BMI2다. 켜지면 AVX-512 러너에서 만든 exe가 사용자 PC에서 죽는다.
  - `/O2`: cmake-rs가 릴리스 플래그를 덮어써서, 없으면 whisper.cpp가 약 8배 느리다.
  - `/MT`: 없으면 exe가 `msvcp140.dll`(VC++ 재배포 패키지)을 요구한다.
  - `CL=""`: 빌드 PC에 환경 변수 `CL`이 cl.exe 경로로 잡혀 있으면 모든 C/C++ 컴파일이 실패하므로 비운다.
  - 설정은 cargo를 `rust/` 안에서 돌릴 때만 읽힌다. 없으면 `build.rs`가 빌드를 멈춘다. 값을 바꾸면 `cargo clean -p whisper-rs-sys`(릴리스는 `--release`)를 먼저 한다.
- **GPU 빌드는 배포하지 않는다.** CI는 CPU 전용이다. 시험용으로 만들 때는 `rust/apps/subtitle_qc`에서:
  - Vulkan: Vulkan SDK 필요. 셰이더 생성기 경로가 260자를 넘으므로 `$env:CARGO_TARGET_DIR`를 아주 짧게 잡는다(예: `subst`한 드라이브). `pnpm tauri build --no-bundle --features vulkan`. 실행에는 그래픽 드라이버의 `vulkan-1.dll`만 필요하다.
  - CUDA: CUDA 12.8과 VS 통합 필요. 시험할 때 `$env:CMAKE_CUDA_ARCHITECTURES='89'`로 한 세대만 만든다. `pnpm tauri build --no-bundle --features cuda`. 실행에는 `cudart64_12.dll`, `cublas64_12.dll`, `cublasLt64_12.dll`(합계 약 770 MB)이 exe 옆이나 PATH에 있어야 하고, 없으면 exe가 아예 뜨지 않는다.
- **whisper.cpp는 `asr` 기능 뒤에 있다.** `tauri.conf.json`의 `build.features`가 앱 빌드에서 켠다. `cargo test --workspace`에서는 끈다: whisper-rs-sys가 링크 검색 경로를 100개 넘게 추가하고, cargo가 그것을 모든 테스트의 `PATH`에 붙여 cmd.exe 한도를 넘긴다(`local_servers`의 테스트가 실패했다). 기능 없이 빌드한 exe는 자가 테스트에서 실패한다.
- 실제 whisper 시험: `SUBTITLE_QC_MODELS=<ggml-tiny-q5_1.bin이 있는 폴더> SUBTITLE_QC_MEDIA=<말소리 파일> cargo test -p subtitle_qc --features asr real_whisper -- --ignored --nocapture`.
- 화면 자동 시험 전에 `CTX_APP_DATA_DIR/settings.json`에 `{"model":"tiny","open_folder_after_run":false}`를 써 둔다. `reveal_folder`와 대화상자는 VersusUp처럼 `window.fetch`에서 가로채고, 가로채기를 확인한 뒤에 누른다.

## VersusUp (`ai_lite/versus_up`, 3.1.0)

- **데이터를 읽고 쓰는 곳은 하나다.** `rust/apps/versus_up/src-tauri/src/library/`가 창과 무관한 서비스(라이브러리 크레이트 `versus_up_core`)이고, 검증·단위 변환·원자적 쓰기·점수 계산·가져오기·내보내기가 모두 여기에 있다. `main.rs`의 명령은 얇은 전달자다. 화면은 파일을 직접 만지지 않는다.
- 데이터는 `HubEnv::data_dir()`의 `library/`(제품 JSON + `images/`), `templates/`, `comparisons/`, `trash/`. 폴더를 감시하다가 밖에서 바뀌면 `library-changed` 이벤트로 화면을 새로 읽는다. 자기가 쓴 파일은 내용 해시로 걸러낸다.
- 기본 템플릿 5개는 `src-tauri/templates/*.json`을 exe에 넣는다. 자가 테스트가 이들을 검증한다. 사용자 템플릿 형식은 `manual.md`에 있다.
- 점수는 템플릿의 절대 기준으로만 계산한다. 용도의 스펙 중 값이 있는 **개수**가 70% 미만이면 "미완성"이다.
- 화면 확인용: 환경 변수 `VERSUSUP_OPEN`(`library`, `product:<id>`, `product:<id>:edit`, `comparison:<id>`)으로 시작 화면을 정한다.
- 실제 옛 프로젝트로 가져오기를 시험할 때(원본은 읽기만 함): `VERSUSUP_LEGACY=<폴더> cargo test -p versus_up -- --ignored`.

### 캡처에서 스펙 읽기 (`library/capture.rs`)

- **모델은 제안만 한다.** 실제 모델들은 단위를 떼고(`2.84 lb` → `2.84`), 멋대로 환산하고(`1.3 kg`, 원화를 달러로), 화면에 없는 제품을 확신도 1.0으로 지어냈다. 그래서 숫자는 모델의 답이 아니라 **모델이 인용한 문장**에서 단위와 함께 읽고, 원화·달러 가격은 `units::parse_price`로 읽고(원화 금액은 `amount`에 보관) 다른 통화는 거절하며, 확인이 안 되는 값에는 경고를 붙이고 확신도를 낮춘다. 검토 화면에서 아무것도 미리 고르지 않고, `Library::apply_capture`가 사용자가 고른 것만 한 번에 쓴다(그사이 값이 바뀌었으면 전부 거절).
- 요청: `/api/chat`, `format`은 템플릿에서 만든 JSON 스키마(스펙마다 `quote` → `value` → `confidence` 순서, 있음/없음·선택형은 enum), `think: false`, 중단할 수 있게 `stream: true`. 속성 순서가 답의 질에 영향을 주므로 `serde_json::Value`로 바꾸지 말 것.
- 네트워크는 Ollama 주소 하나뿐이다(프록시·리다이렉트 끔, http만). 기본 `http://127.0.0.1:11434`, `settings.json`의 `ollama_url`로 바꾼다. `localhost`를 기본으로 쓰지 않는 이유: `::1`을 먼저 시도해 Windows에서 요청마다 2초가 든다.
- 이 PC의 실측(2026-11-30, 한국어 노트북 페이지): `qwen3.5:9b`와 `4b`는 정확(9~15초, 4200px 긴 캡처 46초), `translategemma:12b`는 대체로 맞고 느림, `gemma4:e2b`는 전부 지어냄.
- 실제 Ollama로 시험: `VERSUSUP_CAPTURE=<그림> [VERSUSUP_MODEL=<이름>] cargo test -p versus_up real_capture -- --ignored --nocapture`.
- 앱을 자동 조작할 때 **파일 선택 창**: `__TAURI_INTERNALS__.invoke`는 덮어쓸 수 없다. IPC가 호출 시점의 `window.fetch`를 쓰므로 거기서 `dialog` 명령에 답하고, 존재하지 않는 `plugin:dialog|probe`로 가로채기를 먼저 확인한 뒤에 버튼을 누른다(안 그러면 실제 창이 사용자 화면에 열린다).

### 남은 일

- **TODO: MCP.** 보류됐다. `versus_up_core`를 그대로 쓰는 헤드리스 서버로 만들면 된다.

## Document Scanner (`document/doc_scan`, 2.0.0)

- 이미지 처리는 창과 무관한 `rust/apps/doc_scan/src-tauri/src/imaging/`에 있다: `load`(EXIF 회전, 투명→흰색), `detect`(모서리 검출), `warp`(원근 보정), `signature`(혼합). `session.rs`가 열린 그림과 서명을 들고 명령을 처리한다.
- 화면은 원본 파일을 읽지 않는다. Rust가 긴 변 2400px JPEG를 넘기고(WebView는 EXIF를 따로 적용하므로 좌표가 어긋난다), 모서리 끌기는 캔버스만 다시 그린다. 원본 해상도 계산은 저장할 때만 한다.
- 회전은 픽셀을 돌리지 않고 모서리를 원본 좌표로 되돌려(`to_source_frame`) 편다.
- 서명 위치 계산(`signatureRect` ↔ `signature::rect`)과 혼합식은 `src/geometry.ts`·`Stage.svelte`와 `signature.rs` 두 곳에서 같아야 한다.
- 검출을 바꾸면 정답이 있는 사진 폴더로 재 본다: `DOCSCAN_PHOTOS=<truth.json이 있는 폴더> cargo test -p doc_scan --release detect_photos -- --ignored --nocapture` → 같은 폴더에 `rs_corners.json`. 한 장의 점수만 보고 상수를 고치면 다른 사진이 깨지기 쉽다.

## Scan Desk (`document/scan_desk`, 1.0.0)

- 문서 사진, 스캔, PDF를 쪽마다 Markdown 하나로 바꾼다. 흐름은 보정 → 스캔 → 검토 → 정리.
- 모서리 검출과 원근 보정은 `rust/crates/doc-imaging`을 Document Scanner와 함께 쓴다.
- 작업 스레드 하나가 한 번에 그림 하나만 연다. 쪽마다 바로 저장해 이어서 한다. 상태는 `data_dir()/jobs/<id>/`, 결과는 첫 파일 옆 `<이름>_scan/`.
- 문서는 이 컴퓨터 밖으로 보내지 않는다: 서버 주소는 loopback만, Ollama 클라우드 모델은 목록과 요청에서 뺀다. 이 규칙을 풀지 말 것.
- 읽은 결과를 "확실함"으로 표시하지 않는다. 모델은 틀린 글자를 그럴듯하게 채운다.
- 펼친 책에서 모서리 검출이 한 쪽만 잡으면 다른 쪽이 사라진다. 검출 영역이 한쪽에 치우치면 자르지 않는다(`picture::look`).
- 어떤 모델도 필수가 아니다. `catalog.rs`가 안내 화면의 목록과 내려받기를 맡는다. 사용자가 누를 때만, 고정 URL과 SHA-256으로 받는다. 새 모델을 목록에 넣으려면 같은 시험(`doc_extract_test\bench`)을 돌려 안내 문구를 실측으로 쓴다.
- `ppocr.rs`는 `pure-onnx-ocr`(순수 Rust, DLL 없음)로 PP-OCR을 돌린다. 검출 설정을 낮추지 말 것(줄을 통째로 빠뜨린다). 읽기 순서는 `order()`.
- `structure.rs`(모양 정리, 선택 기능)는 `oar-ocr`로 PP-DocLayoutV3와 SLANet+를 돌린다. 글자는 PP-OCR의 줄만 쓰고, 어느 영역에도 안 든 줄도 반드시 내보낸다. 모델에게 글을 다시 쓰게 하지 말 것.
- **ONNX Runtime은 빌드에 넣지 않는다.** `oar-ocr`·`ort`의 기본 기능(`download-binaries`)을 켜지 말 것. `load-dynamic`으로 사용자가 받은 DLL을 전체 경로로 불러온다. 버전을 바꾸면 DLL 해시와 `ort`의 API 수준을 함께 본다.
- `tokenizers`(oniguruma, C)가 딸려 오므로 빌드에 C 컴파일러가 필요하다.
- PaddleOCR-VL은 짧은 작업 지시문만 알아듣는다. 앱은 `OCR:`만 보내며 표는 줄 글이 된다. 표는 `Table Recognition:`으로 `<fcel>` 표기를 받는데, 어느 쪽이 표인지 아는 방법(레이아웃 분석)이 생기면 그때 변환을 넣는다.
- 보류: 레이아웃 영역을 PaddleOCR-VL에 넘기는 조합. 실제 스캔이 생기면 재고 정한다.
- PDF 렌더링과 Windows OCR은 Windows 내장 API(`winrt.rs`)라 받을 파일이 없다. PDF의 글자 층은 쓰지 않는다.
- 실제 PP-OCR 시험: `SCANDESK_PPOCR=<모델 폴더> cargo test --release -p scan_desk real_ppocr -- --ignored --nocapture`.
- 실제 모양 정리 시험: `SCANDESK_FETCH=<폴더>`로 `real_fetch` 후 `SCANDESK_PPOCR=<폴더> SCANDESK_STRUCTURE=<폴더> cargo test --release -p scan_desk real_structure -- --ignored --nocapture`.
- 실제 PDF·엔진 시험: `SCANDESK_INPUT=<파일> SCANDESK_ENGINE=windows:ko|ollama:<모델> cargo test -p scan_desk real_engines -- --ignored --nocapture`.

## Vectorizer (`image/vectorizer`, 1.0.0)

`rigreader_vectorizer`(1.0.3, 파이썬)를 대체한 앱이다. 리깅 우선에서 벡터 변환과 PSD 레이어 분리 중심으로 바꿨다(2026-11-30).

- 모듈(`rust/apps/vectorizer/src-tauri/src/`): `psd`(레이어 트리, 마스크, 클리핑, ICC), `trace`(vtracer와 프리셋), `shapes`(단색 셰이프는 벡터 경로 그대로), `svg`, `export`(파일 출력), `rig`(앵커 추정과 AE JSX), `preview`(축소본 추적, 최신 요청 우선), `key`(단색 배경 지우기).
- **PSD 읽기는 `rust/apps/vectorizer/ag-psd`(ag-psd 0.3.0 사본)이다.** 고친 점은 그 폴더의 `VENDORED.md`에 있다. 벡터 마스크가 읽히는 공개 버전이 나오면 사본을 지운다. cargo가 path 의존을 워크스페이스 멤버로 넣으므로 사본의 `Cargo.toml`에서 `test = false`, `doctest = false`를 유지한다.
- 릴리스 프로필은 `panic = "abort"`다. `ag-psd`가 손상 파일에서 패닉을 내면 앱이 꺼지므로, 사본을 고치면 `real_files_cut_short_are_errors`를 다시 돌린다.
- 레이어 그림: 저장 픽셀 → ICC에서 sRGB → 레이어 마스크와 그룹 마스크 → 클리핑 레이어는 바탕 레이어의 알파로 자름. 불투명도는 PNG에는 반영하고 SVG에는 속성으로 둔다. 레이어 효과는 그리지 않는다.
- 추적: 알파 128 미만은 투명으로 보고, 투명 픽셀이 있으면 1px 투명 테두리를 덧대 vtracer가 키잉하게 한다(그렇지 않으면 작은 투명 영역이 칠해진다).
- `vtracer`는 `=0.6.5`다. 예전 앱이 쓰던 파이썬 vtracer 0.6.x와 같은 설정에서 같은 경로를 낸다.
- 테스트: `cargo test -p vectorizer`(합성 PSD는 `fixtures.rs`가 ag-psd로 만든다). 실제 파일은 저장소에 없다: `VECTORIZER_FILES=<경로 목록.txt> cargo test --release -p vectorizer real_ -- --ignored --nocapture`.
