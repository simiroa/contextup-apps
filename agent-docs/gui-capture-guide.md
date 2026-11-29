# GUI Capture Tool Guide

이 문서는 `dev-tools/capture-python-gui-apps.ps1` 스크립트를 사용하여 Contexthub 미니앱의 GUI를 자동으로 캡처하는 도구에 대해 설명합니다.

## 1. 개요
GUI Capture Tool은 저장소 내의 모든 Python GUI 앱을 자동으로 실행하고, 창이 뜨면 스크린샷을 찍어 `Diagnostics/gui_captures` 폴더에 저장하는 회귀 테스트용 도구입니다.

## 2. 작동 메커니즘
도구는 다음과 같은 순서로 작동합니다:

1.  **앱 검색**: 지정된 카테고리 폴더에서 `manifest.json`을 찾아 `ui.enabled`가 `true`이고 `entry_point`가 `.py`인 앱을 식별합니다.
2.  **환경 설정**: 앱 실행 전 다음 환경 변수를 설정합니다.
    - `CTX_CAPTURE_MODE=1`: 앱이 캡처 모드로 동작하도록 지시합니다. (UI 배치 최적화 등)
    - `CTX_HEADLESS=1`: 일부 앱에서 불필요한 팝업을 차단하거나 초기화 후 대기하도록 합니다.
    - `PYTHONPATH`: 공유 런타임(기본값: 저장소 옆 허브 체크아웃의 `..\contextup\Runtimes\Shared`, 없으면 `..\Contexthub\Runtimes\Shared`. `-SharedRoot`로 변경)을 가리킵니다.
    - `CTX_SHARED_ROOT`: `<SharedRoot>\contextup`
3.  **앱 실행**: 허브의 `Runtimes\Envs\<category>\Scripts\python.exe`가 있으면 그것을, 없으면 `-PythonExe`(기본 `python`)로 실행합니다.
4.  **창 감지 및 캡처**:
    - Win32 API를 사용하여 해당 프로세스의 가시적인 창 핸들(`HWND`)을 찾습니다.
    - 창을 최상단(`HWND_TOPMOST`)으로 가져온 후 `Graphics.CopyFromScreen`으로 영역을 캡처합니다.
5.  **종료 및 정리**: 캡처가 완료되면 프로세스와 하위 프로세스를 강제 종료합니다.

## 3. 사용 방법

### 전체 앱 캡처
```powershell
.\dev-tools\capture-python-gui-apps.ps1
```

### 특정 앱만 캡처 (테스트용)
```powershell
.\dev-tools\capture-python-gui-apps.ps1 -OnlyApps @("rigreader_vectorizer") -WaitSeconds 15
```

### 대상만 확인 (실행하지 않음)
```powershell
.\dev-tools\capture-python-gui-apps.ps1 -DryRun
```

### 파라미터 설명
- `-OnlyApps`: 캡처할 앱 ID 리스트
- `-WaitSeconds`: 창이 뜰 때까지 기다릴 최대 시간 (기본 20초)
- `-Categories`: 검색할 카테고리 리스트
- `-Clean`: 실행 전 이전 캡처 결과와 로그를 모두 삭제

## 4. 결과 위치
- **로그 기록**: `Diagnostics/gui_capture_log.md`
- **캡처 이미지**: `Diagnostics/gui_captures/<category>/<app_id>.png`

## 5. 주의 사항
- **공유 런타임**: 허브 체크아웃이 저장소 옆에 있거나 `-SharedRoot`로 `Runtimes\Shared` 경로를 넘겨야 합니다.
- **창 포커스**: 캡처 시 창을 강제로 앞으로 가져오므로, 실행 중에는 마우스나 키보드 조작을 삼가야 정확한 캡처가 가능합니다.
