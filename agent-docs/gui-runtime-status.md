# GUI Runtime Status

## Scope

This document tracks the current Qt GUI cleanup state across the 5 Python Qt apps in `contextup-apps`. The 4 Rust + Tauri apps (`youtube_downloader`, `versus_up`, `local_servers`, `auto_lod`) follow `native-apps.md` instead, and `external_apps/monitor_widget` is out of scope.
It is a working inventory, not a final release checklist.

Use it together with:

- `agent-docs/gui-runtime-contract.md`
- `Diagnostics/gui_capture_log.md`
- `Diagnostics/gui_captures/`

## Template Buckets

`ui.template`가 manifest에 있으면 이를 우선 사용한다.
일반적으로 `ui.template`는 메타데이터 태그이며, 런타임 클래스 로더가 아닌 분류/스윕용 식별자로 사용된다.

### Full GUI (3 Apps)

Apps that use the shared Qt shell plus dense panels, previews, and long-form parameter blocks.

Manifested apps:

- `audio_toolbox`
- `marigold_pbr`
- `rigreader_vectorizer`

`image_compare` and `merge_to_exr` left the market on 2026-11-29 (hub built-ins). `doc_scan` (2.0.0) was rewritten as a Rust + Tauri app (`native-apps.md`).

### Compact GUI (0 Apps)

Apps with no multi-input list, only one main preview-or-list surface, and a small set of immediately understandable options.

Manifested apps: none left. `auto_lod` was rewritten as a Rust + Tauri app in 2.0.0 (`native-apps.md`).

`doc_convert` and `split_exr` left the market on 2026-11-29 (hub built-ins).

### Mini GUI (0 Apps)

Small confirm-shell windows with very few options and selection-summary style input.

Manifested apps: none left. `cad_to_obj`, `extract_textures`, `mesh_convert` and
`open_with_mayo` were removed in 2026-11 (stubs or duplicates), and `comfyui_dashboard`
was replaced by `utilities/local_servers`.

### Special GUI (1 App)

Apps that are still Qt-based but should be treated as their own interaction class.

Manifested apps:

- `subtitle_qc`

`versus_up` (3.0.0) and `local_servers` (2.0.0) were rewritten as Rust + Tauri apps (`native-apps.md`).

No manifest declares `ui.template`; the buckets are inferred.

### Out of Scope

These are not part of the generic Qt template pass.

- `external_apps/monitor_widget` — native exe shipped via `external_zip_url`, not a Python Qt app
- hub built-in SystemC apps (`leave_manager`, `pdf_toolkit`, `av_toolbox`, `media_converter`, …) — not market Python payloads

## Low-Risk Cleanup Order

1. Keep the shared runtime compatibility layer stable.
2. Preserve `ConfirmDialog`, `HeaderSurface.manual_btn`, `PreviewListPanel.set_comparative_mode`, and the common palette/metrics fields until no caller depends on them.
3. Verify the low-risk full/compact apps first.
4. Move only the proven mini/special apps after the common template contract is stable.
5. Make shared-runtime changes in the hub repository (`contextup\Runtimes\Shared`).

## Current Risks

- Some apps still call legacy shared-runtime names that need aliases.
- Some apps use `field_bg`, `surface_subtle`, or `preview_min_height` directly, so removing those names too early will break them.
- `special` apps should not be forced into a single generic template before their panel model is understood.
- `ui.template` should be filled on the apps we consider structurally special so the bucket is declared in manifest, not inferred from file names.
- **BaseAppWindow alignment**: all 4 Qt apps inherit `shared/_engine/runtime/base_window.py` `BaseAppWindow` (marigold_pbr, subtitle_qc, audio_toolbox, rigreader_vectorizer).

## Theme Drift

현재 색상 편차는 shared theme 파일이 여러 개라서라기보다, Qt runtime에서 색 출처가 분산돼 있기 때문에 생긴다.

- category별 `theme_contextup.json`은 현재 동일하다.
- Qt 앱의 `ui.shared_theme`는 현재 모두 `contexthub` 공용 계약으로 맞추는 것이 기준이다.
- 과거 `creative_studio_*`, `comfyui_dashboard`처럼 다른 `shared_theme` 이름을 쓰던 앱도 실제 구현은 `contexthub.ui.qt.shell`을 사용하고 있었다.
- 하지만 shared shell의 `ShellPalette`와 실제 `build_shell_stylesheet()` 사이에 하드코딩 색이 섞여 있었다.
- `subtitle_qc`는 app-local `setStyleSheet()`가 많아 shared 색을 다시 덮는다 (`check-gui-theme-contract.py`의 승인 예외).

따라서 색상 정리는 JSON 병합보다 먼저, shared runtime stylesheet 정리와 app-local override 축소 순으로 가는 편이 안전하다.

## Current Decision

현재 유지보수 기준은 다음처럼 고정한다.

- Qt 앱의 공용 테마 계약은 `contexthub` 하나로 고정한다.
- 앱은 컴포넌트 구조를 다르게 가져갈 수 있지만, raw color stylesheet를 새로 늘리지 않는다.
- 다음 정리 패스는 개별 앱 색 수정이 아니라 shared shell role/tone API 도입 후, 상위 offender 앱을 그 API로 옮기는 방식으로 진행한다.

## Validation

공통 계약 검사는 아래 스크립트를 기준으로 한다.

- `python dev-tools/check-gui-theme-contract.py`

2026-03-29 기준 초기 베이스라인은 다음과 같다.

- manifest 계약 오류: 0
- raw color drift 경고: 73

이 경고 수는 이후 앱 정리 패스에서 줄여 나가는 추적 지표로 본다.

## Working Rule

If an app can keep working with a narrow compatibility alias, prefer the alias first.
Only remove a shared name after the corresponding apps have been recaptured and verified.

## Surface Gap Audit

카드 사이에 다른 색이 비치는 문제는 아래 순서로 확인한다.

1. 캡처에서 줄이 보이는 위치가 `card`와 `card` 사이인지, `card` 내부 preview/inset인지 먼저 구분한다.
2. 해당 앱에서 `QScrollArea`, `setWidget(...)`, `viewport()`, `setContentsMargins(...)`, `setSpacing(...)`를 찾는다.
3. 스크롤 body나 viewport가 비는 구조면 `surfaceRole="content"` 적용 여부를 본다.
4. 큰 면적 preview/inset이 `field_bg`를 직접 쓰면 `subtle` 또는 별도 preview role로 바꾼다.
5. spacing을 임시로 `0`으로 줄였을 때 줄이 사라지면 background role 누락 문제로 본다.
6. spacing이 `0`이어도 색 차가 남으면 `card_bg`, `content_bg`, `surface_subtle`, `field_bg` 토큰 대비 문제로 본다.

현재 `content` role 우선 적용 대상 패턴은 다음과 같다.

- `QScrollArea` + `setWidget(scroll_body)`
- `QScrollArea.viewport()`가 빈 영역을 노출하는 리스트/갤러리
- 카드 안쪽에 body container를 두고 section spacing으로 여백을 만드는 compact/special 앱
