# 앱 배치 기준

기준일: 2026-11-28

새 앱을 만들거나 기존 앱을 손보기 전에, 그 기능이 어디에 있어야 하는지 이 문서로 먼저 판정한다. 과거에 제거한 앱의 기록은 `agent-docs/native-parity-and-removal.md`에 있다.

## 1. 네 가지 자리

### 0. 삭제

아래 중 하나라도 해당하면 없앤다.

- **이미 있는 기능**: 허브 내장 앱이나 다른 도구가 같은 일을 한다. 예: 커스텀 노드 설치는 ComfyUI-Manager가 한다.
- **경우마다 따로 구현해야 하는 핵심**: 핵심 기능이 대상마다(프레임워크, 생태계, 파일 종류마다) 따로 구현해야만 동작한다. 범위를 OS나 파일이 직접 알려 주는 관찰 기능까지로 줄이고, 줄여서 쓸모가 없으면 없앤다. VibePortManger가 서버 재시작, 포트 변경, 외부 프로세스 편입까지 다루려다 중단된 것이 이 경우다.
- **스텁**: 핵심 기능이 동작하지 않는다.

### 1. 허브 내장 (`ContextUp.SystemC`, C#)

네 조건을 모두 만족해야 한다.

| 조건 | 뜻 |
|---|---|
| 두루 쓰임 | 특정 직군이나 특정 외부 도구 없이도 대부분의 사용자에게 쓸모가 있다 |
| 파일 중심 | 우클릭으로 파일이나 폴더를 받아 결과를 파일로 낸다 |
| 성능이 중요 | 파일 크기나 개수에 비례해 기다림이 생기거나, 우클릭 즉시 떠야 한다 |
| 가벼운 의존성 | AI 모델이나 수 GB 다운로드가 없고, 사양이 자주 바뀌지 않는다 |

마지막 조건이 있는 이유: 내장 앱은 고칠 때마다 허브 릴리즈가 필요하다.

### 2. 마켓 파이썬 앱 (이 레포)

파이썬 생태계가 필요한 기능이 여기에 온다. AI 모델(torch, diffusers), 분야 전용 라이브러리, 자주 고치는 틈새 도구가 그렇다. 대신 1~2초의 시작 지연과 카테고리 venv 용량을 감수한다.

### 3. 마켓 네이티브 앱 (Rust + Tauri, 이 레포의 `rust/`)

파이썬 생태계가 필요 없는 앱은 여기에 온다(2026-11-30 결정). 외부 프로그램을 감싸는 앱, 시스템 도구, 데이터와 화면 위주의 앱이 그렇다. venv가 없어 설치가 가볍고 바로 뜬다. 첫 앱은 `utilities/youtube_downloader`이다. 구조와 규칙은 `native-apps.md`.

AI 모델처럼 파이썬 생태계가 핵심인 앱(`marigold_pbr`, `audio_toolbox`)은 마켓 파이썬 앱으로 남는다.

### 4. 외부 네이티브 앱 (`external_zip_url`)

소스와 릴리즈가 별도 저장소에 있는 앱이다. 이 레포에는 매니페스트, 매뉴얼, 아이콘만 둔다. 지금은 해당 앱이 없다(`monitor_widget`은 2.0.0에서 이 레포의 Rust 앱이 됐다).

### 판정 순서

1. 삭제 조건에 해당하는지 본다.
2. 내장 조건 네 가지를 모두 채우면 내장이다.
3. 파이썬 생태계(AI 모델, 분야 전용 라이브러리)가 핵심이면 마켓 파이썬이다.
4. 나머지는 마켓 네이티브(Rust + Tauri)다.

### 언어와 배포에 관한 사실

- 허브는 `entry_point`가 `.exe`로 끝나면 카테고리와 상관없이 venv 없이 바로 실행한다(`ProcessRunner.PathResolution.cs`의 `IsNativeExecutable`). 그래서 언어 제약은 허브가 아니라 배포 경로에서 생긴다.
- 이 레포의 네이티브 앱은 CI가 Windows에서 빌드한다(`rust/build.ps1`). 매니페스트의 `native_build.exe`가 가리키는 exe를 `package_apps.py`가 앱 zip에 넣는다.
- 허브 Host와 SystemC는 self-contained 단일 파일로 배포된다. 그래서 사용자 PC에 .NET 런타임이 있다고 가정하지 않는다. C# 마켓 앱을 만들면 런타임을 포함하거나 외부 저장소로 운영해야 한다.

## 2. 모든 앱에 공통인 운영 규칙

- **실행 중 환경을 고치지 않는다.**
  - `pip install -U` 같은 자기 업데이트는 금지다.
  - 허브는 venv 패키지 목록이 세대 기록(`.generation-packages.json`)과 정확히 같은지 검사한다.
  - 목록이 달라지면 손상으로 판정하고 venv 전체를 다시 만든다.
- **외부 도구는 `Externals`에 둔다.** 받을 때 체크섬이나 고정 버전으로 검증한다. 허브의 7-Zip 부트스트랩과 같은 방식이다.
- **종료와 삭제는 범위를 제한한다.** 앱이 직접 만든 것, 또는 사용자가 확인한 것만 종료하거나 지운다. 포트 번호로 일괄 종료하지 않는다.
- **버전을 올리기 전에 기동을 확인한다.** 허브의 현재 공유 런타임에서 앱이 뜨는지 본다. 공유 런타임에서 사라진 함수를 import해 기동이 실패한 사례가 있다(`audio_toolbox`, 2026-11).
- **마켓 ZIP은 그것만으로 실행돼야 한다** (2026-11-29 충족).
  - 일반 허브는 ZIP에 든 것만 배포한다. 허브가 카테고리 도우미를 가져오는 `Apps_market/<category>`가 비어 있기 때문이다.
  - 그래서 `package_apps.py`가 카테고리 `_engine`, `shared/_engine`, `runtime_bootstrap.py`를 앱 ZIP 루트에 함께 넣는다. `main.py`는 `<app>/_engine`을 먼저 찾는다. 자세한 규칙은 `HUB_CONTRACT.md` §5.
  - 앱마다 엔진 사본을 갖는다. 그래서 `_engine`을 고쳐도 그 앱의 버전을 올려 새로 배포한 앱에만 반영된다. 같은 카테고리 앱을 함께 올릴지 정한다.
- **모든 파이썬 앱은 `execution.self_test: true`를 둔다.** 허브는 설치와 복구 때 `CTX_SELF_TEST=1`로 진입점을 실행하고, 0으로 끝나지 않으면 새 버전을 적용하지 않는다. `main.py`는 이때 기능 모듈만 import하고 창 없이 끝난다. `ImportError`를 잡아 0으로 끝내는 일반 실행 경로를 타면 안 된다.
- **개발 모드 허브에서 시험할 때는 빌드한 패키지를 넣는다.** 허브는 링크된 `Apps_market`을 거부하고, 세대에는 레포 루트의 `shared/`가 들어가지 않는다. `package_apps.py`로 빌드한 뒤 `dev-tools/stage_hub_catalog.py <허브 폴더>`로 `Apps_market`에 풀어 넣으면 사용자가 받는 것과 같은 것을 시험한다.

## 3. 현재 판정 (2026-11-30)

| 앱 | 자리 | 근거 |
|---|---|---|
| `marigold_pbr`, `audio_toolbox` | 2 | AI 모델 |
| `subtitle_qc` | 3 | AI 모델이지만 whisper.cpp가 파이썬 없이 같은 일을 함. 2.0.0에서 Rust + Tauri로 다시 작성 |
| `scan_desk` | 3 | 틈새 작업. 모델은 따로 설치된 로컬 서버(Ollama 등)나 Windows 내장 OCR을 쓰므로 앱은 파이썬 불필요 |
| `doc_scan` | 3 | 틈새 작업. 2.0.0에서 Rust + Tauri로 다시 작성(`image`, `imageproc`), 파이썬 불필요 |
| `vectorizer` | 3 | 이미지와 PSD/PSB 레이어를 SVG로. vtracer가 Rust라 파이썬 불필요. 레이어별 PNG와 AE 리그 내보내기는 1.1.0에서 뺐다(PNG는 허브 내장 `psd_explode`) |
| `rigreader_vectorizer` | 0 (삭제됨) | 리깅 우선에서 벡터 변환·PSD 레이어 분리 중심으로 콘셉트를 바꿔 `vectorizer`(3)로 대체. 2026-11-30 |
| `auto_lod` | 3 | 틈새 작업. 2.0.0에서 Rust + Tauri로 다시 작성(meshoptimizer), 파이썬 불필요 |
| `versus_up` | 3 | 파일 중심이 아닌 데이터·화면 위주 앱. 3.0.0에서 Rust + Tauri로 다시 작성 |
| `youtube_downloader` | 3 | 두루 쓰이지만 파일 중심도 성능 중심도 아님. `Externals`의 `yt-dlp.exe`와 Deno를 실행만 함. 2.0.0에서 Rust + Tauri로 다시 작성 |
| `doc_convert` | 1 (마켓에서 삭제됨) | 허브 v2.1.0 `pdf_toolkit` Convert로 옮김. 2026-11-29 `apps-prune`에서 제거 |
| `image_compare` | 1 (마켓에서 삭제됨) | 허브 v2.1.0 내장 `image_compare`(같은 id)로 옮김. 2026-11-29 제거 |
| `merge_to_exr`, `split_exr` | 1 (마켓에서 삭제됨) | 허브 v2.1.0 Texture Toolkit EXR Pack/Split으로 흡수. 2026-11-29 제거 |
| `comfyui_dashboard` | 0 (삭제됨) | `local_servers`의 ComfyUI 고정 항목으로 대체. `comfyui/` 카테고리와 함께 2026-11-28 제거 |
| `local_servers` | 3 | 필요할 때 여는 도구. Windows TCP 표와 프로세스 정보만 읽고 관리자 권한 없음. 2.0.0에서 Rust + Tauri로 다시 작성 |
| `monitor_widget` | 3 | 상주 위젯, 관리자 권한 필요. 2.0.0에서 Rust + Tauri로 다시 작성 |

## 4. 결정 기록

- **VFX/3D 작업은 "두루 쓰임"으로 본다** (2026-11-28). 허브 사용자의 대다수가 이 분야이기 때문이다. 내장으로 옮길 때 지원 코덱이나 포맷 범위가 마켓 앱보다 좁으면, 줄이지 말고 넓힌다. `doc_convert`도 같은 원칙이다.
- **포트 앱은 필요할 때 여는 도구다** (2026-11-28). 백그라운드 감시와 알림은 범위 밖이다.
- **`monitor_widget`은 이 레포에서 관리하고, 포트 탭·정리 도구·속도 측정을 그대로 둔다** (소유자, 2026-12-22). 포트 탭이 `local_servers`와 겹쳐도 삭제 후보로 다시 올리지 않는다. 프로세스 종료는 확인을 거친다.
- **2026-12-22 기능 삭제** (소유자 승인): `vectorizer` 레이어별 PNG(허브 `psd_explode`)와 AE 리그 내보내기, `versus_up` VersusUp 2 가져오기, `subtitle_qc` GPU 경로. `doc_scan`과 `scan_desk`의 겹침은 결정하지 않았다.
- **EXR 흡수 보류를 푸는 방법** (2026-11-28)
  - 2026-07에 보류한 근거는 허브 `docs/superpowers/specs/2026-07-15-texture-toolkit-design.md` §2, §7, §13에 있다. Magick.NET이 이름 붙은 멀티채널 EXR(`layer.R/G/B/A`)을 RGBA로 뭉갠다는 것이었다.
  - 해법은 Magick.NET 대신 OpenEXR 자체 라이브러리(C API)를 허브에 직접 붙이는 것이다.
  - 이 바인딩은 `image_compare`의 EXR 채널 선택에도 함께 쓴다.

## 5. 포트 앱 범위 (`utilities/local_servers`)

`comfyui_dashboard`를 대체한 마켓 앱의 범위다.

| 넣는다 | 뺀다 |
|---|---|
| 열려 있는 TCP 포트, PID, 프로세스 이름, exe 경로. 시스템 프로세스는 토글로 숨긴다 | 프레임워크 자동 감지 |
| 웹 페이지 제목 확인. 포트가 새로 열릴 때만, UI 스레드 밖에서 한다 | 외부 프로세스 편입, 재시작 |
| 브라우저로 열기, URL 복사, exe 폴더 열기. 명령줄은 누를 때만 조회한다 | 포트 편집, 리버스 프록시 |
| 고정 항목: 이름, 예상 포트, 선택적으로 시작 명령과 작업 폴더 | 원격 호스트, UDP |
| 종료: 앱이 띄운 프로세스, 또는 사용자가 확인한 PID만 | 포트 번호로 일괄 종료 |

ComfyUI는 고정 항목 하나가 된다: 시작 명령, 폴더, 8188 포트. 기존 대시보드의 나머지 기능은 이렇게 옮겨 간다.

- 업데이트와 커스텀 노드 설치: 브라우저의 ComfyUI-Manager가 맡는다.
- GPU 사용량: `monitor_widget`이 보여 준다.
- 로그 보기: 앱이 직접 띄운 프로세스라면 그 출력으로 보여 준다.

`comfyui/` 카테고리는 지웠다. 허브 쪽에 남은 정리:

- `Runtimes/Shared/contextup/utils/comfy_server.py`가 지워진 `ComfyUIService`를 import한다. 이 파일을 import하는 곳은 없으니 지운다.
- `AppPayloadLayoutBootstrapper.cs`의 `BootstrapAppCategories`에 `comfyui`와 `video`가 남아 있어 빈 폴더를 만든다.
- `ModelManagementService.cs`의 `comfyui` 카테고리 분기는 더 이상 쓰이지 않는다.
