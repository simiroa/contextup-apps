# Apps Market Release Guide

`simiroa/contextup-apps`를 GitHub Actions로 릴리즈/배포할 때 따라야 하는 규칙 문서입니다.

## 1. 목표

- Hub 설치 시 `404`/메타 불일치/아이콘·매뉴얼 누락을 방지한다.
- `market.json` + 릴리즈 ZIP + raw 리소스(icon/manual) 경로를 항상 일치시킨다.

## 2. 현재 Hub 동작 기준

- 마켓 목록은 `https://raw.githubusercontent.com/simiroa/contextup-apps/main/market.json`에서 읽는다.
- 앱 설치 ZIP URL은 `market.json`의 `zip_url`을 그대로 사용한다.
- 아이콘은 `market.json`의 `icon_url`을 그대로 사용한다.
- 매뉴얼은 `market.json` 값이 아니라 아래 규칙으로 고정 생성된다 (`MarketplaceService.cs`).
  - `https://raw.githubusercontent.com/simiroa/contextup-apps/main/{category}/{id}/manual.md`
- 따라서 `manual.md`는 반드시 `main` 브랜치의 앱 폴더에 존재해야 한다.

## 3. 리포 구조 규칙

- 루트:
  - `market.json`
  - 카테고리 폴더(`3d`, `ai`, `ai_lite`, `audio`, `document`, `external_apps`, `image`, `utilities`)
- 앱 폴더:
  - `{category}/{app_id}/manifest.json` (필수)
  - `{category}/{app_id}/main.py` 또는 엔트리 파일 (필수)
  - `{category}/{app_id}/icon.png` 또는 `icon.ico` (강력 권장)
  - `{category}/{app_id}/manual.md` (필수, 없으면 패키징 실패)

## 4. market.json 스키마 규칙

`market.json`은 `package_apps.py`가 생성한다. 손으로 고치지 않는다. 각 항목 필드:

- `id`, `name`, `description`, `version`, `category`, `icon_url`, `zip_url`

예시:

```json
{
  "id": "auto_lod",
  "name": "Auto LOD",
  "description": "Generate textured LOD meshes with a simple scale-and-iterations workflow.",
  "version": "1.0.1",
  "category": "3d",
  "icon_url": "https://raw.githubusercontent.com/simiroa/contextup-apps/main/3d/auto_lod/icon.png",
  "zip_url": "https://github.com/simiroa/contextup-apps/releases/latest/download/auto_lod.zip"
}
```

`manifest.json`에 `external_zip_url`이 있는 앱(`external_apps/monitor_widget`)은 ZIP을 만들지 않고 그 URL을 `zip_url`로 쓴다. `https://`로 시작하고 `.zip`으로 끝나야 한다.

## 5. ZIP 규칙

- ZIP 파일명: `{id}.zip`
- 내용(모두 ZIP 루트, `manifest.json` 옆):
  - 앱 폴더 파일
  - 카테고리와 앱 requirements를 합친 `requirements.txt`, 앱에 없으면 카테고리의 `python_version.txt`
  - `main.py`가 `"_engine"`을 쓰면 카테고리 `_engine/`
  - `shared/_engine/` (항상. 허브 `contextup/ui/qt`의 패널들도 이것을 import한다)
  - `runtime_bootstrap.py`
- 일반 허브는 ZIP에 든 것만 배포하므로 ZIP 하나로 실행돼야 한다. 앱은 `<app>/_engine`을 먼저 찾고, 앱 폴더가 `sys.path[0]`이라 `shared`와 `runtime_bootstrap`도 찾는다.
- 압축률이 100배를 넘는 파일(무음 wav 등)은 압축하지 않고 넣는다. 허브는 250배를 넘는 항목이 있으면 ZIP 폭탄으로 보고 설치를 거부한다.
- 런타임 캐시/로그/가상환경/`__pycache__`를 넣지 않는다.

## 6. GitHub Actions 흐름 (`.github/workflows/market-release.yml`)

1. `package_apps.py`로 `dist/{id}.zip`과 `market.json` 생성
2. 실행마다 새 태그 `assets-<run_number>`로 릴리즈를 만들고 ZIP을 올린 뒤 `--latest`로 표시
3. 변경된 `market.json`을 `[skip ci]`로 커밋/푸시 (ZIP이 먼저 올라가야 새 버전을 본 허브가 옛 ZIP을 받지 않는다)
4. `assets-*` 릴리즈는 최신 5개만 남기고 나머지를 삭제

`zip_url`은 `/releases/latest/download/`를 쓰므로 릴리즈가 바뀌어도 `market.json`은 바뀌지 않는다.

`main` 푸시 전 로컬 점검:

```powershell
python .github/scripts/validate_apps.py
python .github/scripts/package_apps.py --check-only
```

## 7. 변경 시 주의사항

- `id` 또는 `category` 변경 시 ZIP 파일명, `zip_url`, `icon_url`, `manual.md` 경로가 모두 함께 바뀐다.
- `manual.md`/`icon.png`만 바꾼 경우에도 `main` 반영이 필요하다 (릴리즈 ZIP만 갱신하면 반영 안 됨).

## 8. 장애 대응

- 증상: 설치 시 `404`
- 1차 확인: Hub 로그의 실제 다운로드 URL을 직접 GET
- 원인 분류: `market.json` URL 오류, 최신 `assets-*` 릴리즈에 자산 누락, 릴리즈 단계 실패
- 조치: 워크플로를 다시 실행해 새 `assets-*` 릴리즈를 만든다 (`workflow_dispatch`).

## 9. 배경: 불변 릴리즈 태그 (2026-04, 2026-07)

이 저장소는 GitHub 불변 릴리즈가 켜져 있다. 한 번 릴리즈에 쓴 태그는 삭제해도 같은 이름으로 다시 만들 수 없고(`tag_name was used by an immutable release`), 기존 릴리즈의 자산은 덮어쓸 수 없다. 그래서 고정 태그를 갱신하던 예전 방식은 폐기했고, 실행마다 새 태그를 만든다. 릴리즈 태그를 삭제 후 같은 이름으로 재생성하지 않는다. 경위는 `docs/superpowers/specs/2026-07-15-marketplace-immutable-safe-releases-design.md`에 있다.
