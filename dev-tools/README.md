# Local App Test Tools

이 폴더는 `contextup-apps` 안에서 GUI 앱을 캡처하고 Qt 테마 계약을 검사하기 위한 로컬 도구 모음이다.

## 전제 조건

- Python 3.11, PySide6, 대상 앱의 카테고리 의존성이 현재 Python 환경에 설치되어 있어야 함
- 허브 체크아웃이 이 저장소 옆에 있어야 함: `..\Contexthub\Runtimes\Shared` (앱의 `runtime_bootstrap.py`도 이 경로를 찾는다)

## 포함 스크립트

- `capture-python-gui-apps.ps1`: Python GUI 앱들을 순회하며 창 캡처와 로그 생성 (`agent-docs/gui-capture-guide.md`)
- `gui_capture_launcher.py`: 캡처 대상을 골라 위 스크립트를 실행하는 Qt 런처
- `run-gui-capture-launcher.ps1`: PATH의 `python`(PySide6 필요)으로 런처 실행
- `check-gui-theme-contract.py`: `ui.shared_theme`, 삭제 패널 사용, raw color 검사

## 앱 직접 실행

```powershell
python .\image\merge_to_exr\main.py "C:\path\to\image.png"
```

## 주의

- 일부 앱은 공유 런타임 외에 모델, 외부 바이너리, 설치형 도구가 추가로 필요하다.
- GUI 앱은 실행 후 창이 열린 상태로 대기하는 것이 정상이다.
- GUI 회귀는 `capture-python-gui-apps.ps1` 기준 스크린샷과 `Diagnostics/gui_capture_log.md`를 함께 본다.
