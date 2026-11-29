# Local Test Setup

## 목적

허브에 설치하지 않고 이 저장소의 앱을 개별적으로 실행해 보는 최소 로컬 테스트 경로를 정리한다.

## 핵심 아이디어

이 저장소만으로는 앱이 실행되지 않는다. 카테고리 `_engine`과 앱 코드가 허브 공유 런타임(`contextup` 패키지, `config/i18n`)을 전제로 동작하기 때문이다.

공유 런타임 원본은 허브 체크아웃의 `Runtimes\Shared`다. 앱 `main.py`는 `runtime_bootstrap.resolve_shared_runtime()`으로 이 경로를 찾는다.

1. `CTX_SHARED_RUNTIME_ROOT` 또는 `CTX_SHARED_ROOT`(의 부모)가 있으면 그것을 쓴다.
2. 없으면 저장소 옆의 `..\contextup\Runtimes\Shared`를, 그것도 없으면 예전 체크아웃 이름 `..\Contexthub\Runtimes\Shared`를 찾는다.

허브 체크아웃이 다른 위치에 있으면 직접 지정한다.

```powershell
$env:CTX_SHARED_ROOT = "D:\src\contextup\Runtimes\Shared\contextup"
```

## 추천 절차

1. 허브 체크아웃이 로컬에 있는지 확인
2. 필요한 Python 패키지(카테고리 `requirements.txt` + 앱 `requirements.txt`) 설치 확인
3. 앱 `main.py`를 실제 파일 경로와 함께 실행
4. 파일 선택이 귀찮으면 `CTX_HEADLESS=1`로 카테고리 `_engine/manuals/headless_inputs` 샘플 입력을 쓴다
5. GUI 수정 후에는 `dev-tools/capture-python-gui-apps.ps1`로 회귀 캡처

## 관련 기록

- GUI 이슈 유형: `agent-docs/gui-issue-playbook.md`
- 캡처 도구: `agent-docs/gui-capture-guide.md`
