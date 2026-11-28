# contextup-apps

ContextUp 허브(소스: `simiroa/Contexthub` 저장소)의 앱 마켓에 올라가는 미니앱 소스 저장소다. 앱은 `{category}/{app_id}/` 폴더에 있고, 각 폴더의 `manifest.json`이 앱을 정의한다. 루트 `market.json`이 마켓 목록이다.

## 앱 (14개)

- `3d`: `auto_lod`
- `ai`: `marigold_pbr`, `subtitle_qc`
- `ai_lite`: `versus_up`
- `audio`: `audio_toolbox`
- `document`: `doc_convert`, `doc_scan`
- `external_apps`: `monitor_widget` (네이티브 exe, 다른 저장소에서 빌드해 `external_zip_url`로 배포)
- `image`: `image_compare`, `merge_to_exr`, `rigreader_vectorizer`, `split_exr`
- `utilities`: `local_servers`, `youtube_downloader`

앱별 설명과 테스트 상태는 `APP_TEST_LIST.md`를 본다.

## 검증

```powershell
python .github/scripts/validate_apps.py
python .github/scripts/package_apps.py --check-only
```

`validate_apps.py`는 manifest 필수 필드, `manual.md`, entry point, requirements 형식을 검사한다. `--check-only`는 ZIP을 만들지 않고 `market.json`이 앱 폴더와 일치하는지만 확인한다.

## 릴리즈

`main`에 앱 폴더 변경이 푸시되면 `.github/workflows/market-release.yml`이 돈다. `package_apps.py`가 앱마다 `dist/<id>.zip`을 만들고 `market.json`을 다시 생성해 커밋한다. 그다음 실행마다 새 `assets-<run_number>` 릴리즈를 `--latest`로 만들고, `assets-*` 릴리즈는 최신 5개만 남긴다. `market.json`의 `zip_url`은 `https://github.com/simiroa/contextup-apps/releases/latest/download/<id>.zip`로 고정이다. ZIP에는 앱 폴더와, 카테고리와 앱 requirements를 합친 `requirements.txt`가 들어간다. 앱에 `python_version.txt`가 없으면 카테고리 것을 넣는다. 일반 허브는 ZIP에 든 것만 배포하므로, 앱이 쓰는 카테고리 `_engine/`, `shared/_engine/`, `runtime_bootstrap.py`도 함께 넣는다(`HUB_CONTRACT.md` §5). 허브는 설치 때 각 앱의 self-test를 돌려 뜨지 않는 버전을 막는다. `external_zip_url`이 있는 앱은 ZIP을 만들지 않고 그 URL을 `zip_url`로 쓴다.

## 작업 문서

에이전트와 기여자는 `AGENTS.md`와 `agent-docs/`부터 읽는다. 허브와 앱 사이의 실행 계약은 `HUB_CONTRACT.md`에 있다.
