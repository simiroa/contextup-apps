# wave 2: `vectorizer` 1.0.0 — `rigreader_vectorizer` 대체 (2026-12-01)

브랜치 `refs/heads/claude/rigreader-rust-6e99d2` (base `main` 0b51056). 푸시·병합 안 함.
- `0df694f` chore(vectorizer): ag-psd 0.3.0 사본(수정 포함)
- `cba3eae` feat(vectorizer): 새 앱 + 옛 앱·파이썬 파일 삭제 + 문서
- `5fe5df4` fix(vectorizer): 회색 ICC 프로필 적용, 버려진 추적 스레드 상한

## 병합할 때 볼 것

- `rust/Cargo.toml` members 한 줄 `"apps/vectorizer/src-tauri"`. cargo가 path 의존 `apps/vectorizer/ag-psd`를 자동으로 멤버로 넣는다(사본 Cargo.toml에서 test/doctest 끔).
- `rust/Cargo.lock`, `rust/pnpm-lock.yaml`: 추가만(크레이트 82개, 기존 버전 변경 없음). 충돌 시 손으로 풀지 말고 `pnpm install` + `cargo build`.
- `rust/web-shell`: 변경 없음. Vite dev 포트 1451.
- `market.json`: rigreader_vectorizer 항목을 vectorizer로 교체. 형제 브랜치와 자동 병합된다.
- 삭제: `image/rigreader_vectorizer`, `image/_engine`, `image/{requirements,python_version,external_libraries}.txt`. `image/.gitkeep`은 남김.
- `git merge-tree`로 본 충돌: `agent-docs/{app-placement, architecture, gui-runtime-status, new-app-guidelines, native-apps, templates/README}.md`, `rust/Cargo.toml`, lock 파일. 대부분 "둘 다 유지".
  - `app-placement.md`: 원래 `rigreader_vectorizer, doc_scan` 한 줄 → `doc_scan` 줄(그 브랜치 값) + `vectorizer`(3) + `rigreader_vectorizer`(0).
  - `gui-runtime-status.md`: 합친 뒤 Qt 앱 수·목록·BaseAppWindow 줄을 다시 세야 한다.
  - `architecture.md`: 내가 `image`를, doc_scan이 `document`를 뺐다 → "`ai`처럼".
- 안 고친 것: `shared/_engine/utils/headless_inputs.py`의 `IMAGE_IDS`에 `rigreader_vectorizer`가 남음(공유 파일, 무해).

## 검증 (5fe5df4)

- `cargo test --workspace` 통과(vectorizer 33개 + `#[ignore]` 2개), vectorizer clippy 경고 없음.
- `build.ps1` 전체(앱 5개 + 자가 테스트), 이후 `-App vectorizer` 재빌드, `package_apps.py` → `dist/vectorizer.zip`, `--check-only` 일치, `validate_apps.py` 0/0, theme contract 0.
- zip에서 푼 exe: 자가 테스트, 창 캡처 ko/en, CDP 17단계 ko/en 전부 통과(페이지 오류 0, stderr 전부 CTXLOG1). 대화상자·폴더 열기는 `window.fetch` 가로채기(probe 확인).
- 실제 PSD(저장소 밖, 읽기만): 450개 파일·레이어 4171개 렌더, 패닉 0, 거부 14(CMYK 13, Duotone 1). 셰이프 215개를 벡터 경로로, 저장 픽셀과 최대 1.5% 차이.
- psd-tools `composite()` 대조(31개 파일, 237개 레이어 중 151개만 비교): 149개 일치, 2개는 셰이프 경계·P3 색역 밖 색.
  **빠진 86개**: 효과 14, 클리핑 22, 마스크 걸린 그룹 25, 숨김 25 → 클리핑·그룹 마스크 규칙은 합성 파일로만 확인.
  색 프로필: Adobe RGB, P3·Rec2020(D:ench), ProPhoto 3개 레이어(픽셀의 0.1~0.5%만 차이, 최대 18), 회색 8·16비트(2 이내).
- 300MB 넘는 파일 3개(1.1GB/741MB/719MB): 전 레이어 렌더 35/19/21초, 최대 메모리 2.0/1.4/1.2GB(테스트 바이너리 기준).
- 손상 사본 248개(릴리스 프로필): 패닉 없음.
- 옛 파이썬 파이프라인과 같은 실제 PSD 비교(기준 = psd-tools `composite()`, 흰·검 바탕 평균 차이 0~255):
  효과 없는 15개 레이어 옛 10.3 → 새 0.4(전부 나음). **효과(획·색 오버레이) 있는 6개는 옛 5.0 → 새 22.0** — 1.0.3은 효과를 그렸고 새 앱은 안 그린다.
  클리핑 레이어는 1.0.3에서 빈 SVG, 새 앱은 내용이 나옴.
- AE 경로 변환은 옛 파이썬 `parse_d_to_ae_paths`와 하위 경로 184개 일치.

## 알려진 한계

- 취소·설정 변경으로 버려진 추적은 뒤에서 끝까지 돈다(동시에 최대 3개). 노이즈 많은 큰 그림은 한 번에 수십 초.
- 1GB급 PSD는 미리보기와 변환이 파일을 각각 읽는다(합치면 수 GB).

## 확인 못 한 것

- 실제 허브 설치·우클릭 실행, After Effects에서 JSX 실행, 실제 캐릭터 리그 PSD(이 PC에 없음), 실제 PSB(합성만), 끌어 놓기, 네이티브 파일 대화상자·탐색기(가짜 응답으로만).

## 사용자(소유자)에게 남은 결정

1. 레이어별 PNG는 허브 내장 **PSD 레이어 분리**(`psd_explode`)와 겹친다. 둘 다 둘지.
2. 마켓 앱 한글 이름: 허브는 `Name_vectorizer` 문자열이 있어야 "벡터 변환"을 보여 준다(허브 저장소 작업). 지금은 "Vectorizer".
3. id가 바뀌어 1.0.3 설치 사용자는 자동으로 넘어오지 않는다. 옛 zip은 새 릴리즈에서 빠진다.
4. 배경 지우기는 가장자리에서 이어진 색만(글자 O 안쪽은 남음).
5. 레이어 효과·SVG에 없는 혼합 모드는 재현하지 않는다.
6. 효과 중 흔한 **색 오버레이**(표준 모드)는 작게 추가할 수 있다(요청 시).
7. 파이썬 1.0.3의 vtracer 1.0.0 문제: 소유자 지시대로 건드리지 않음. 이 브랜치가 병합·릴리즈될 때까지 새 설치는 실패할 수 있다.

## 시험 도구 (세션 scratchpad, 지워질 수 있음)

`C:\Users\HG_maison\AppData\Local\Temp\claude\1e1f2ad1e1a9fde7\e41621d6-01a7-48a5-9d30-6a037ef58cab\scratchpad\`
- `e2e\{cdp.mjs,e2e.mjs,capture.ps1}`: `node e2e.mjs <앱 폴더> <inputs> <작업 폴더> <포트> ko|en` (inputs는 `make_inputs.py`로 만든다. 포트는 9290~9389 밖)
- `compare_render.py`, `golden\run_old.py`, 스파이크 도구(`spike\`, `scan_psds.py`, `pyref\`)

## 참고: 스파이크(2026-11-30)

`psd` 0.3.5는 16비트를 0레이어로 읽고 CMYK·PSB 거부. `ag-psd` 0.3.0은 psd-tools와 일치하나 `vmsk` 별칭 버그·CMYK/Duotone 거부·ICC 미적용 → 사본 수정 + `moxcms`(옵션 A 채택).
