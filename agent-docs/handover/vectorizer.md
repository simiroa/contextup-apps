# 인계: `vectorizer` 1.0.0 (2026-12-01)

이 대화를 보지 않은 에이전트용. 수치와 병합 상세는 같은 폴더의 `wave2-rigreader_vectorizer.md`.

## 상태 한 줄
구현·검증·커밋 완료. 남은 것은 병합, 릴리즈, 소유자 결정이다. 반쯤 된 작업(`wip:`)은 없다.

- 워크트리: `C:\Users\HG_maison\Documents\contextup-apps\.claude\worktrees\rigreader-rust-6e99d2`
- 브랜치 `refs/heads/claude/rigreader-rust-6e99d2`, base `main` 0b51056. **푸시·병합 안 함.**
- 커밋: `0df694f` ag-psd 사본 / `cba3eae` 앱·옛 앱 삭제·문서 / `5fe5df4` 회색 ICC·추적 스레드 상한 / `137dec0` 시험 도구

## 목표
Python `rigreader_vectorizer` 1.0.3을 버리고, 이미지 벡터화 + PSD 레이어 분리 중심의 새 앱 `vectorizer`(Rust + Tauri + Svelte)로 대체. 리깅은 선택.
지켜야 할 규칙: `agent-docs/native-apps.md`, 커밋만(푸시·`main` 병합 금지), 20MB 넘는 다운로드는 먼저 묻기, 시험 중 실제 파일 창·탐색기·브라우저 금지, 허브 체크아웃은 읽기 전용, 사용자 PSD는 읽기만, 보고는 한국어.

## 소유자 결정 10개 (모두 구현됨)
1. id `vectorizer`, 이름 "Vectorizer"/"벡터 변환", 1.0.0. `image/rigreader_vectorizer`와 `image`의 파이썬 파일 삭제, `market.json` 교체, `app-placement.md`에 0(삭제)→3 기록.
2. 우클릭 + 앱 안 파일 목록(+/−, 끌어 놓기, 여러 개). `png jpg jpeg webp bmp gif tif tiff psd psb`.
3. PSD 출력 체크박스 3개(기본 켜짐): 레이어별 PNG+JSON / 레이어별 SVG / 그룹 `<g>` SVG 하나. 일반 이미지는 SVG 하나.
4. 레이어 트리 체크박스, 그룹은 자식 일괄, 숨김은 해제. 텍스트·스마트 오브젝트는 저장 픽셀.
5. "After Effects 리깅용 내보내기": 이름 기반 앵커 + JSX, 기본 꺼짐, PSD에만. 1.0.3 버그는 이식하지 않고 수정.
6. AI 배경 제거 없음. "단색 배경 지우기"(가장자리 색). 매뉴얼은 사진에 텍스처 툴킷 배경 제거를 안내.
7. 프리셋 4개(로고·일러스트, 사진, 선화, 픽셀 아트), 세부 슬라이더 접기, 원본/결과 나란히 확대·이동 미리보기(축소 사본).
8. `ag-psd` 0.3.0 사본 + `vmsk` 별칭 수정 + `moxcms` ICC→sRGB. CMYK·Duotone은 "RGB로 바꿔 저장하세요".
9. 기본 저장 `<이름>_vector`(원본 옆), 출력 버튼으로 변경.
10. 병합 전까지 마켓의 1.0.3은 그대로, `vtracer<1` 고정·1.0.4 없음.

## 스파이크 결과
- 이 PC에 리그 PSD 없음. 일반 디자인 PSD만(E:, 중복 제외 약 470개, PSB 0개).
- `psd` 0.3.5 불가(16비트 0레이어, CMYK·PSB 거부). `ag-psd` 0.3.0은 psd-tools와 일치하나 벡터 마스크 전부 누락, CMYK/Duotone 거부, ICC 미적용.
- `vtracer =0.6.5`는 파이썬 vtracer 0.6.x와 경로 동일.

## 어디에 있나
- 코드 `rust/apps/vectorizer/src-tauri/src/`: `psd trace shapes svg export rig preview key picture color settings main` + 테스트 `tests fixtures real_files`
- 화면 `rust/apps/vectorizer/src/`, 마켓 폴더 `image/vectorizer/`
- 고친 ag-psd `rust/apps/vectorizer/ag-psd/` (`VENDORED.md`. Cargo.toml의 `test=false, doctest=false` 유지)
- 시험 도구 `rust/apps/vectorizer/e2e/` (`README.md`에 순서). scratchpad의 스파이크 도구는 필요 없어 옮기지 않음.

## 명령 (워크트리에서)
```
cd rust; cargo test --workspace            # cargo: %USERPROFILE%\.cargo\bin
./rust/build.ps1 -App vectorizer           # 자가 테스트 포함
python .github/scripts/package_apps.py; python .github/scripts/package_apps.py --check-only
python .github/scripts/validate_apps.py; python dev-tools/check-gui-theme-contract.py
```

## 완료·검증 (5fe5df4 기준)
워크스페이스 테스트(vectorizer 33 + ignored 2), clippy, 빌드·자가 테스트, 패키징·검증 스크립트, zip exe의 ko/en CDP 17단계와 창 캡처, 실제 PSD 450개 렌더(패닉 0), psd-tools 대조 149/151, 손상 사본 248개 패닉 0.
`137dec0`은 시험 도구만 추가: 저장소 사본의 `make_inputs.py`는 실제 PSD 없이 한 번 실행했고, 저장소 위치에서 e2e 전체는 다시 돌리지 않음. theme·validate는 0건.

## 남은 일 (순서대로)
1. `main`에 병합(doc_scan·subtitle_qc와 함께). 충돌: `agent-docs/*`, `rust/Cargo.toml` members, `Cargo.lock`, `pnpm-lock.yaml`(손으로 풀지 말고 `pnpm install` + `cargo build`).
2. 병합 뒤 `gui-runtime-status.md`의 Qt 앱 수·목록 다시 세기, `architecture.md`는 "`ai`처럼".
3. 병합 트리에서 위 명령 전부 + 전체 `./rust/build.ps1`.
4. 릴리즈(소유자/상위 세션 판단).
5. 아래 열린 결정을 소유자에게 확인.
6. 가능하면: 실제 허브 설치·우클릭, After Effects에서 JSX 실행, 실제 리그 PSD·PSB, 끌어 놓기.

## 위험
- **레이어 효과를 안 그림**: 효과 있는 6개 레이어는 원본 차이 1.0.3 5.0 → 새 앱 22.0(효과 없는 15개는 10.3 → 0.4).
- 클리핑·그룹 마스크 규칙은 합성 파일로만 확인. AE JSX는 실행해 본 적 없음.
- 릴리즈 프로필 `panic=abort`: ag-psd를 고치면 `real_files_cut_short_are_errors`를 다시 돌릴 것.
- id가 바뀌어 1.0.3 설치 사용자는 자동으로 안 넘어옴. 릴리즈 전까지 1.0.3 새 설치는 vtracer 1.0.0 때문에 실패할 수 있음(손대지 말라는 지시).
- 버려진 추적 스레드는 뒤에서 끝까지 돎(최대 3개). 1GB급 PSD는 메모리 수 GB.

## 열린 결정 (소유자)
1. 허브 내장 `psd_explode`와 레이어 PNG 분리가 겹침: 둘 다 둘지.
2. 허브 목록의 한글 이름은 허브 저장소에 `Name_vectorizer` 필요.
3. 색 오버레이 효과를 추가할지(작은 작업).
4. 단색 배경 지우기가 글자 안쪽의 갇힌 색은 남기는 것으로 괜찮은지.
