# Handoff: Monitor Widget 마켓 등록 (2026-07-27) — 검토 후 이 파일 삭제

## 이 파일이 있는 이유

`Contexthub` 메인 레포 에이전트의 상시 정책: **이 레포(`Contexthub-Apps`)는 기본적으로 손대지 않는다.**
별도로 관리되는 마켓 앱 레포이고, 메인 레포 세션이 관례적으로 편집하지 않는다.

2026-07-27, 사용자의 명시적 요청("마켓등록 진행해줘")으로 예외를 적용했다.
이 파일은 **정책을 한 번, 의도적으로 굽혔다는 표시**다. 이후 세션(어느 레포든)이 읽고
등록을 유지할지 판단한 뒤, 결정이 어느 쪽이든 이 파일을 삭제하면 된다.

## 무엇이 추가되었나

`external_apps/monitor_widget/` — **이 레포의 첫 "외부 페이로드" 앱**이다.
매니페스트·매뉴얼·아이콘만 이 레포에 있고, 실제 페이로드(zip)는 소스 레포
[`simiroa/Monitor_widget`](https://github.com/simiroa/Monitor_widget)의 Releases에 있다.

> **카테고리 이름 이력**: 처음엔 `native`로 만들었다가 `external_apps`로 옮겼다.
> `native`는 런타임 특성(venv 없음)만 말할 뿐 "소스가 이 레포 밖에 있다"는 핵심을 담지 못해서다.
> **카테고리 이름은 실행 동작에 영향이 없다** — 허브의 `ProcessRunner.PathResolution.cs:31`이
> `entry_point`가 `.exe`로 끝나면 카테고리와 무관하게 네이티브로 처리한다. 순수 분류용이다.
>
> 다만 `external_apps`에는 성격이 다른 둘이 공존한다:
> - **포인터형** (`notepad_test` 등): 절대경로로 외부 exe를 가리키고 페이로드가 없다
> - **페이로드형** (이 앱): zip이 전체 런타임(~44MB)을 폴더에 설치한다
>
> 둘 다 "이 레포 밖에서 빌드된 앱"이라 같은 카테고리로 묶었다. 마켓 설치가 개발용 포인터
> 매니페스트를 같은 경로에서 자연스럽게 대체하는 이점도 있다.

기존 앱들과 근본적으로 다른 점:

| | 기존 마켓 앱 | monitor_widget |
|---|---|---|
| 런타임 | Python + 카테고리 venv | **C++/Qt6 네이티브 exe** |
| 소스 위치 | 이 레포 안 (`main.py`) | **별도 레포** `simiroa/Monitor_widget` |
| 페이로드 | 이 레포에서 zip 생성 | **소스 레포 Releases의 zip** (exe + Qt DLL) |
| venv | 카테고리별 생성 | **생성 안 함** (`ProcessRunner`가 네이티브면 조기 반환) |
| 권한 | 일반 | **관리자 필수** (자기 승격) |
| 크기 | 수 MB | **~44MB** (zip ~18MB) |

## 왜 번들이 아니라 마켓인가

ContextHub 배포판에 포함하는 안(`Apps_system`)도 검토했으나 마켓을 택했다:

1. **구조적 불일치** — `release.yml`이 번들하는 `Apps_system`은 `ContextHub.SystemC.exe`가
   호스팅하는 앱 전용이다(매니페스트가 전부 `entry_point: ${BIN}/ContextHub.SystemC.exe`).
   monitor_widget은 MinGW/CMake로 빌드된 다른 레포의 독립 exe라, 번들하려면 크로스 레포
   아티팩트 스테이징 단계를 CI에 새로 만들어야 한다.
2. **독립 버전 관리** — 번들하면 위젯 수정마다 ContextHub 릴리즈가 필요하다.
   마켓은 `market.json`의 `version`으로 독립 배포되고, `InstallationService.UpdateAppAsync`가
   네이티브 앱 업데이트를 이미 지원한다(zip → 추출 → 복사).
3. **리스크 격리** — 위젯에 미해결 heap corruption(`docs/IMPLEMENTATION_STATUS.md`)이 남아 있고
   관리자 권한이 필수다. 번들하면 ContextHub 기본 구성 요소로 보여 안정성 인식이 묶인다.

용량(44MB)은 근거로 쓰지 않았다 — Host·SystemC 둘 다 `--self-contained` 단일 파일이라
릴리즈가 이미 크다.

## 계약(`HUB_CONTRACT.md`) 준수 상태

| 조항 | 상태 |
|---|---|
| §3.1 manifest v1.2+ | ✅ |
| §3.2 `manual.md` 필수 | ✅ |
| §3.3 `icon.png` 선호 | ✅ (`icon.ico`에서 128×128 생성, ico도 동봉) |
| §3.4 entry_point 파일 존재 | ✅ `monitor_widget.exe` |
| §3.5~6 `CTX_APP_ROOT` / `CTX_SHARED_ROOT` | N/A — Python 전용 조항 |
| §3.7 `CTX_APP_DATA_DIR` 밖 쓰기 금지 | ⚠️ **부분 미준수** (아래) |
| §3.9 `[ctx] window_ready` stdout | ❌ 미구현 (조항 자체가 "Planned hub" 표기) |

### §3.7 관련 — 의도적 예외 2건

1. **`status.json`을 앱 폴더에 쓴다 (허브가 강제)**
   ContextHub의 `ProcessAppMonitor.cs:127`이 `Path.Combine(app.FolderPath, "status.json")`을
   3초마다 읽는다. 트레이·퀵런처의 실시간 수치가 여기 달려 있어 **옮기면 연동이 깨진다.**
   허브 쪽 계약이 앱 계약보다 우선하는 지점이다.

2. **로그를 앱 폴더 `logs/`에 쓴다 (미해결)**
   `CTX_LOG_DIR`이 §2.3에서 "planned"라 허브가 아직 주입하지 않는다. 도입되면 정리 대상.
   현재는 5MB × 3개로 자동 회전하므로 무한 증가하지는 않는다.

명령 채널(`command.txt`)은 계약이 명시한 전환기 폴백
`%LOCALAPPDATA%\Contexthub\monitor_widget\`을 따른다.

## 외부 페이로드 파이프라인

매니페스트 최상위의 `external_zip_url`이 이 앱을 나머지와 구분한다:

```json
"external_zip_url": "https://github.com/simiroa/Monitor_widget/releases/latest/download/monitor_widget.zip"
```

`.github/scripts/package_apps.py`는 이 필드가 있으면
**zip을 만들지 않고**(`dist/`에 아무것도 안 생김), requirements 병합·`python_version.txt`
폴백도 건너뛰며, `market.json`의 `zip_url`에 이 URL을 **그대로** 쓴다.
44MB 빌드 산출물이 버전마다 이 레포 git 히스토리에 쌓이는 걸 막기 위한 것이다(LFS 미사용).

스크립트는 URL이 **https 스킴**이고 **`.zip`으로 끝나는지** 검사하고 아니면 `exit(1)`한다.
허브의 `InstallationService.Lifecycle.cs` `TryValidatePackageDownloadUrl`이 설치 시점에
같은 걸 요구하기 때문에, CI에서 미리 걸러 사용자가 설치 실패를 보지 않게 한다.

## 업데이트 방법

이 폴더에는 exe가 없다. 페이로드는 소스 레포가 소유한다.

```
1. simiroa/Monitor_widget 레포에서 수정 + 빌드
2. package_portable.bat 실행  → Release\portable 생성 (~44MB, 24파일)
3. Release\portable 내용을 monitor_widget.zip으로 압축
   (manifest.json/manual.md/icon 포함 — 설치 폴더에 그대로 풀린다)
4. simiroa/Monitor_widget 레포의 Release에 monitor_widget.zip을 자산으로 업로드.
   `external_zip_url`이 `releases/latest/download/...`라 최신 릴리즈가 자동으로 서빙된다.
5. 이 폴더 manifest.json의 version을 갱신하고 커밋 → 이 레포 CI가 market.json을 재생성한다.
```

`package_portable.bat`은 GL/D3D DLL 4종(38.8MB)과 로그·빌드 산출물을 제외한다.
제외 근거와 되돌리는 조건은 스크립트 주석에 있다.

## 알려진 제약

- **관리자 권한 필수.** `app.manifest`는 `asInvoker`이고 `main.cpp`의 `ensureElevated()`가
  자기 승격한다. `requireAdministrator`로 되돌리면 ContextHub의 `ProcessRunner`
  (`UseShellExecute=false` + stdout 리다이렉트)가 **Win32 error 740으로 아예 못 띄운다.**
- 프로세스별 GPU/VRAM(PDH·DXCore)과 프로세스별 네트워크(ETW)는 환경에 따라 실패한다.
  전체 GPU 수치는 NVML로 읽으므로 영향받지 않는다. `manual.md`에 문서화됨.
- 미해결 heap corruption 이슈가 소스 레포에 문서화되어 있다.
