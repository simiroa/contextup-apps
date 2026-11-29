# Local App Test Tools

이 폴더는 `contextup-apps` 안에서 GUI 앱을 캡처하고 Qt 테마 계약을 검사하기 위한 로컬 도구 모음이다.

## 전제 조건

- Python 3.11, PySide6, 대상 앱의 카테고리 의존성이 현재 Python 환경에 설치되어 있어야 함
- 허브 체크아웃이 이 저장소 옆에 있어야 함: `..\contextup\Runtimes\Shared`, 없으면 예전 이름 `..\Contexthub\Runtimes\Shared` (앱의 `runtime_bootstrap.py`도 같은 순서로 찾는다)

## 포함 스크립트

- `capture-python-gui-apps.ps1`: Python GUI 앱들을 순회하며 창 캡처와 로그 생성 (`agent-docs/gui-capture-guide.md`)
- `gui_capture_launcher.py`: 캡처 대상을 골라 위 스크립트를 실행하는 Qt 런처
- `run-gui-capture-launcher.ps1`: PATH의 `python`(PySide6 필요)으로 런처 실행
- `check-gui-theme-contract.py`: `ui.shared_theme`, 삭제 패널 사용, raw color 검사
- `stage_hub_catalog.py`: 빌드한 `dist/*.zip`을 허브 체크아웃의 `Apps_market/<category>/<id>`에 풀어 넣는다. 개발 모드 허브가 사용자가 받는 것과 같은 패키지를 설치하고 self-test를 돌린다.

## 허브에서 시험

```powershell
python .github/scripts/package_apps.py
python dev-tools/stage_hub_catalog.py ..\contextup youtube_downloader
```

허브 2.0부터는 모든 파이썬 앱이 복사된 세대 폴더에서 돈다. 링크된 `Apps_market`은 거부되고, 세대에는 레포 루트의 `shared/`가 들어가지 않으므로 소스 폴더를 그대로 넣으면 대부분의 앱이 뜨지 않는다.

## 앱 직접 실행

```powershell
python .\image\rigreader_vectorizer\main.py "C:\path\to\image.png"
```

## 주의

- 일부 앱은 공유 런타임 외에 모델, 외부 바이너리, 설치형 도구가 추가로 필요하다.
- GUI 앱은 실행 후 창이 열린 상태로 대기하는 것이 정상이다.
- GUI 회귀는 `capture-python-gui-apps.ps1` 기준 스크린샷과 `Diagnostics/gui_capture_log.md`를 함께 본다.
