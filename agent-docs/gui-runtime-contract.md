# GUI Runtime Contract

## 목적

이 문서는 `contextup-apps`에서 Qt 기반 앱을 정리할 때 기준이 되는 공통 계약을 정리한다.
핵심 목적은 다음과 같다.

- 앱별 UI 모양 차이는 허용하되, 공통 컴포넌트 이름과 속성은 안정적으로 유지한다.
- 번역, 테마, 컬러, 여백, 공통 헤더/패널 규칙을 shared runtime 쪽으로 모은다.
- 리팩토링 순서를 낮은 리스크부터 잡는다.

## 템플릿 분류

Qt 앱은 아래 4개 템플릿으로 본다.

### 1. Full GUI

미리보기와 배치/리스트를 함께 다루고, preset/parameter가 여러 개 있으며, 접이식 내보내기나 실행 옵션까지 가지는 작업 화면형 앱이다.

예시 성격:

- 이미지 변환/비교/벡터화
- 문서 스캔
- 오디오 스템 분리, 단일 이미지 PBR 생성

### 2. Compact GUI

다중 input list가 없고, `preview`나 `list` 중 하나만 있으며, 파라미터가 많지 않아 한 화면에서 바로 확인 가능한 1단 실행형 앱이다.

예시 성격:

- 단일 source 입력 + 짧은 상태/실행 화면
- 단순 옵션 몇 개와 바로 실행되는 툴
- input, status, execute가 수직으로 정리되는 앱

### 3. Mini GUI

옵션이 많지 않고, 다중 input을 지원하더라도 리스트가 아니라 총량/선택 요약/확인 중심인 작은 confirm shell에 가까운 창이다.

예시 성격:

- 확인 후 콘솔/백엔드 흐름으로 넘기는 confirm shell
- 현재 선택 요약과 단일 CTA만 필요한 작은 유틸리티
- 입력 리스트보다 "선택된 항목 몇 개를 실행할지" 확인이 중요한 앱

### 4. Special GUI

일반 공통 템플릿으로 묶기 어려운 앱이다.
비교/리뷰/워크스페이스/대시보드처럼 상호작용 규칙이 강하다.

## Shared Runtime 계약 (API surface)

Qt 앱들은 K14 디자인 문서에 나열된 아래 shared API를 공통으로 믿고 사용한다.

### Core Components
- `build_shell_stylesheet`, `HeaderSurface`, `apply_app_icon`, `attach_size_grip`, `get_shell_metrics`, `get_shell_palette`, `refresh_runtime_preferences`, `runtime_settings_signature`, `run_confirm_dialog`, `set_surface_role`, `set_button_role`, `set_badge_role`, `qt_t`
- `BaseAppWindow`: 공통 Qt GUI 윈도우 베이스 클래스 (창 상태 복원, 핫 리로드 타이머 등 제공)

### Common Components
- `ExportFoldoutPanel`, `FixedParameterPanel`

### Optional Components
- `PreviewListPanel`
- `AssetWorkspacePanel`
- `ComparativePreviewWidget`
- `CollapsibleSection`
- `ElidedLabel`
- `DropListWidget`
- `get_shell_accent_cycle`
- `set_transparent_surface`

## Deleted / Banned Components

다음 컴포넌트 및 패널은 디자인 단순화를 위해 삭제/금지되었으며, 어떠한 앱에서도 사용하거나 참조할 수 없다. (D1 / Zero-caller 패널)

- `ExportRunPanel`
- `PresetParameterPanel`
- `ParameterControlsPanel`
- `QueueManagerPanel`
- `ResultInspectorPanel`
- Hub's `VideoPreviewCard` (Hub-only)

## Template Enum Policy (`ui.template` = Tag Only)

- **`ui.template` is an inventory/capture tag only.**
- 앱 `manifest.json`의 `ui.template` 필드(full/compact/mini/special)는 순수하게 메타데이터 관리, 앱 인벤토리 분류, 그리고 GUI 캡처 스윕(capture-sweep) 스크립트에서 참조하기 위한 태그일 뿐이다.
- 런타임 프레임워크가 이 태그 값을 읽어 특정 클래스를 로드하거나 윈도우 구조를 동적으로 주입하는 등의 런타임 클래스 로더 역할을 수행해서는 안 된다.
## K2: Base Class Standardization Rule (공용 윈도우 베이스 클래스 표준화)

- **Standardize on `BaseAppWindow` for Qt GUI application windows to consolidate settings persistence, frameless window flags, custom icon handling, and runtime preferences reload timing.**
- 공통 `BaseAppWindow`를 표준으로 도입하여 창 상태/위치 복원(`QSettings`), 프레임리스 윈도우 플래그, 마우스 드롭 이벤트 처리, 테마/설정 핫 리로드 타이머 등 공통 보일러플레이트 로직을 통합 관리한다.
- 개별 앱에서의 불필요한 보일러플레이트 중복 코드를 제거하고 강한 결합을 방지하기 위해 공용 런타임 내 표준 `BaseAppWindow`를 상속하여 구현하는 것을 권장한다. (앱별 사용 현황은 `gui-runtime-status.md`에 있다)

## Two-Plane SSOT Concept (단일 진실 공급원)

공유 런타임(Shared Runtime) 소스 코드의 동기화 및 릴리즈 구조는 다음 **Two-Plane SSOT** 개념을 철저히 따른다.

1. **Product Shared runtime original** = `Hub Runtimes/Shared`
   - 실제 서비스 환경에서 구동되는 프로덕션 런타임 소스의 원본(Original)이다.
2. **Local dev** = 허브 체크아웃의 `Runtimes/Shared`
   - 이 저장소에는 미러가 없다. 앱의 `runtime_bootstrap.py`가 저장소 옆 `../contextup/Runtimes/Shared`를 찾는다.
3. **Market ZIP never contains Shared runtime code.**
   - 배포 마켓에 업로드되는 각 개별 앱의 ZIP 파일은 어떠한 경우에도 Shared runtime 코드를 내장하거나 포함해서는 안 된다. Shared runtime은 플랫폼 서비스(Hub)에서 공통으로 로드하고 제공한다.
4. **Release Gate (K13) requirement:**
   - Shared runtime 코드는 이 저장소에서 수정하지 않는다.
   - Shared runtime의 동작이나 코드를 변경할 때는 반드시 **연관된 Hub의 커밋/PR을 명시하거나 동기화(sync) 계획**을 함께 릴리즈 게이트 문서에 기재해야 한다.

## Theme Contract

Qt GUI의 테마 계약은 이제 선택 사항이 아니라 고정 규칙으로 본다.

- `ui.shared_theme`는 Qt 앱에서 `contexthub`만 사용한다.
- 앱별 컴포넌트 구조 차이는 허용하지만, 색상/톤/표면/강조 규칙은 shared runtime이 담당한다.
- `special` 앱도 레이아웃과 상호작용만 특수할 뿐, 색 체계는 공통 계약을 따른다.

### 금지 규칙

유지보수 비용을 줄이기 위해 아래 패턴은 신규/정리 코드에서 금지한다.

- 앱 코드에서 raw hex 색 (`#RRGGBB`, `#RRGGBBAA`)을 직접 넣는 `setStyleSheet()`
- 앱 코드에서 `rgb(...)`, `rgba(...)`를 직접 조합하는 로컬 stylesheet
- 같은 역할의 버튼/배지/패널을 앱마다 다른 색 조합으로 재정의하는 것

### 권장 방식

- 버튼, 배지, 패널, 상태 강조는 shared shell의 role/tone helper 또는 동등한 property API로 지정한다.
- 앱 코드는 레이아웃과 상태만 결정하고, 시각 토큰 조합은 shared runtime으로 올린다.
- 예외가 필요하면 shared runtime에 role을 추가한 뒤 앱에서 그 role을 사용한다.

### 레이아웃 권장 방향 (2026-11-29 개정)

강제 규칙이 아니라 기본값이다. 앱의 성격상 맞지 않으면 따르지 않아도 되고, 그때는 이유를 한 줄 남긴다.
기준은 허브의 SystemC 도구 대화상자(C# WPF)이고, 값은 모두 공용 셸 토큰(`contextup/ui/qt/theme_metrics.py`,
`theme_palette.py`)에 있다. 앱은 숫자를 직접 쓰지 않고 `shared/_engine/components/shell_layout.py`의 도우미
(`build_frame`, `section`, `panel`, `well`, `field`, `row`, `space`)를 쓴다.

- **창 뼈대.** `build_frame()`으로 만든다: 제목줄(카드 없이 창 바탕 위, 창 버튼은 올렸을 때만 배경), 본문, 아래 버튼 줄
  (왼쪽 상태 글자, 오른쪽 버튼), 모서리 크기 손잡이. 부제목은 제목의 툴팁으로만 보인다.
- **면은 최대 세 단계.** 창(#16181B) → 패널(`panel()`, #232629, 라운드 8, 테두리 없음) 또는 우물(`well()`, #151719 + 1px 테두리,
  라운드 8: 캔버스·미리보기·파일 목록) → 입력(#2E3237, 채움). 구역은 상자 없이 제목과 간격으로 나눈다(`section()`,
  objectName `card`는 아무것도 그리지 않는다). 패널 안 패널, 카드 안 카드는 두지 않는다.
- **간격은 이름 붙은 자리.** 창 안쪽 20 · 제목줄→본문 12 · 구역 사이 16 · 패널 안쪽 12 · 라벨→입력 6 · 입력 행 사이 12 ·
  한 줄 안 버튼·컨트롤 사이 8 · 본문→아래 버튼 줄 16 · 구역 안쪽 0. `space("row_gap")`처럼 이름으로 읽는다.
- **라운드.** 창 16 · 패널과 우물 8 · 버튼·입력·팝업 6 · 안쪽 강조 4 · 칩은 알약형. 안쪽 라운드는 바깥 라운드에서 안쪽 여백을 뺀 값보다 크지 않게.
- **버튼은 다섯 가지, 높이 36.** 주(primary) · 보조(secondary, 역할 없는 버튼의 기본) · 고스트 · 위험(danger) · 아이콘(36×36).
  켜고 끄는 보기 전환은 `segment`(선택 시 #454B52). 주 버튼은 창마다 하나, 아래 버튼 줄 맨 오른쪽 ([취소(고스트)][주]).
  입력칸 옆 동작(분석, 찾아보기)은 보조. `pill`·`subtle`은 보조·고스트의 다른 이름으로만 남아 있다.
- **출력 설정은 아래 버튼 줄의 출력 버튼 하나로.** 저장 위치·형식·완료 후 폴더 열기를 본문 구역으로 만들지 않고,
  주 버튼 왼쪽에 `OutputButton`(`shared/_engine/components/output_button.py`)을 둔다. 버튼 글자는 `→ 원본 옆 · WAV`처럼
  지금 저장 위치를 보여 주고, 누르면 메뉴에서 위치(앱이 정한 장소 + "Choose folder…"), 형식, "Open folder when done",
  "Open output folder"를 고른다. 기본 저장 위치는 원본 옆(또는 앱이 정한 하위 폴더)으로 두고, 작업 폴더(앱 설치 폴더)에는 쓰지 않는다.
- **입력.** 36 높이, 채움, 라벨은 위에 12 SemiBold(`field()` 또는 objectName `fieldLabel`), 문장형(대문자 X).
  체크박스는 라벨을 오른쪽에 둔다.
- **목록과 표.** 파일 목록·대기열 같은 단순 목록(`QListWidget`)은 우물, 머리글 있는 표·트리는 배경 없이 행 구분선(#292D31).
  선택은 회색(#454B52), 파랑은 주 버튼·포커스·체크 표시에만 쓴다.
- **글자.** 창 제목 16 · 구역 제목 14 SemiBold(`sectionTitle`) · 라벨 12 · 본문 13 · 도움말 12 흐림(`summaryText`) · 캡션 11.
  앱 코드에 px·pt 크기나 글꼴 이름을 쓰지 않는다(공용 테마가 Segoe UI를 지정한다).
- **창 크기.** 좁은 창 460~560, 중간 660~880, 넓은 창 1100~1320(논리 px). 최소 크기는 기본보다 작게.
- **행 높이를 일정하게.** 길이가 바뀌는 상태 글은 한 줄로 줄이고(`ElidedLabel`), 전체 내용은 툴팁으로 보인다.
- **작업표시줄 아이콘.** `pythonw`로 실행되면 Windows가 창을 python으로 묶는다. 고유 `AppUserModelID`와 `QApplication.setWindowIcon`으로 앱 아이콘이 보이게 한다.
- **허브 버전.** 앱은 `contextup` 패키지만 가져오고(`contexthub` 별칭은 쓰지 않는다), `build_window_frame`이 있는 허브 셸
  (허브 브랜치 `qt-shell-csharp-tokens`, v2.1.0 다음 릴리즈)을 전제로 한다. 셸 이름은 `getattr` 기본값 없이 바로 읽고,
  예전 허브용 분기는 두지 않는다. 그래서 셸 변경과 앱 변경은 함께 내보낸다.

### 가독성 점검표 (참고용)

통과/실패 게이트가 아니라, "다른 앱보다 읽기 어렵다"는 느낌이 들 때 원인을 찾는 순서다. 값은 2026-11-29 공용 팔레트 기준이다.

| 항목 | 기준 | 측정 방법 |
|---|---|---|
| 글자 대비 | 본문·보조 글자 모두 배경 대비 4.5:1 이상 (WCAG AA) | 팔레트 색으로 대비 계산. 본문 `text`/`app_bg` 16.15:1, 보조 `text_muted`/패널 5.95:1, 입력칸 위 5.05:1 |
| 글꼴 | 영문·숫자·경로가 많은 화면은 `Segoe UI` 우선, 한글은 `Malgun Gothic`으로 대체 | 공용 테마가 `font-family: "Segoe UI"`를 지정하고 한글은 Windows가 맑은 고딕으로 대체한다. 앱이 따로 지정하지 않는다 |
| 글자 크기 | 본문 13px, 보조 글자 12px 이상 | 공용 `mutedSmall`·칩은 11px, `eyebrow`·`fieldLabel`은 12px |
| 위계 | 한 행에서 강한 글자는 하나(이름). 나머지(포트, 프로세스)는 `text_muted` | 같은 밝기의 긴 경로가 이름과 경쟁하면 경로는 툴팁으로 |
| 흐린 행 | 팔레트의 `text_muted`를 쓴다 | Qt의 `palette().placeholderText()`는 이 테마에서 `#ffffff`라 흐려지지 않는다 |
| 구분선 | 장식용이라 대비가 낮아도 된다(`divider`/`app_bg` 1.28:1). 구분이 안 보이면 간격으로 보완 | |

이 방향은 허브 공용 셸(`contextup/ui/qt`)이 제공한다. 기본 위젯(역할 없는 버튼, 체크박스, 목록, 표, 메뉴, 탭, 툴팁)까지 셸이 그리므로,
앱의 로컬 stylesheet는 앱에만 있는 것(색 견본 등)으로 줄인다. Qt 스타일시트는 `data:` 이미지를 읽지 못하므로 아이콘은 파일 경로로 넣는다.

### 현재 안정화한 호환 항목

- `HeaderSurface.manual_btn` alias 유지
- `PreviewListPanel.set_comparative_mode()` 호환 유지
- `ShellPalette.surface_subtle` / `field_bg` / `border` 유지
- `ShellMetrics.preview_min_height` / `primary_button_height` / `header_*` 유지
- `confirm_dialog.py` 복구

## Manifest 지정

권장 규칙:

- `ui.framework`: 실제 렌더링 엔진
- `ui.shared_theme`: 공통 테마 계약
- `ui.template`: `full`, `compact`, `mini`, `special` 중 하나를 명시할 때 사용 (순수 메타데이터/태그 용도)

## 문서화 기준

이 저장소에서 문서화는 두 층으로 나눈다.

### 설계/규칙

`agent-docs/`에 둔다.

- 공통 계약
- 템플릿 분류
- 작업 우선순위
- 리스크 기준

### 실행 결과/진단

`Diagnostics/`에 둔다.

- GUI 캡처 로그
- 실패한 앱과 traceback
- 특정 날짜의 정리 결과

## 리스크 우선순위

리팩토링은 아래 순서로 진행한다.

1. shared runtime alias 복구
2. confirm dialog 같은 공통 모듈 복구
3. 템플릿 분류 정리
4. low-risk 앱부터 캡처 재검증
5. 남은 특수 앱은 별도 축으로 관리

## 현재 판단

현재 상태에서는 다음 해석이 가장 안전하다.

- `full gui`: 이미지/문서/오디오의 고밀도 Qt 앱
- `compact gui`: 다중 입력 리스트 없이 바로 확인 가능한 1단 실행형 GUI
- `mini gui`: 총량/선택 요약/확인 중심의 작은 confirm shell
- `special gui`: 리뷰/대시보드/다운로더처럼 상호작용 규칙이 강한 앱

이 분류는 UI 스타일이 아니라, 유지보수 방식과 shared runtime 계약의 강도에 맞춘 분류다.

## Enforcement

공통 계약은 문서만으로 끝내지 않는다.

1. shared runtime은 role/tone 기반 스타일 API를 제공한다.
2. manifest 검사는 Qt 앱의 `ui.shared_theme = contexthub`를 확인한다.
3. 검사 스크립트는 앱 코드의 raw color stylesheet를 경고 또는 실패 대상으로 수집한다.
4. 승인된 legacy 예외는 별도 `EXEMPT`로 분리하고, 실제 drift와 혼동하지 않는다.
