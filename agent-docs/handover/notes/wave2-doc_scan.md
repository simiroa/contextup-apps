# wave 2: doc_scan 2.0.0 (Rust + Tauri) 인수 메모

브랜치 `refs/heads/claude/doc-scan-rust-7c4241` (base `main` 0b51056). 푸시·병합 안 함.
커밋: `59cb658`(본체) → `7f836d4`(창 위치 복원 실패 시에도 창 표시).

## 앱 폴더(`rust/apps/doc_scan`, `document/doc_scan`) 바깥에서 바꾼 것

- `rust/web-shell`: **변경 없음** (아이콘·캔버스는 앱 안에 둠).
- `rust/Cargo.toml`: members에 `"apps/doc_scan/src-tauri"` 한 줄 (`local_servers` 다음).
- `rust/Cargo.lock`(+364줄), `rust/pnpm-lock.yaml`(+25줄): 추가만, 삭제 0. `image` 0.25 + `imageproc` 0.27(default-features 끔) 계열. 네이티브(C/C++) 의존성 없음.
- 삭제: `document/_engine/`, `document/requirements.txt`, `document/python_version.txt`, `document/external_libraries.txt`, `document/doc_scan/main.py`. `document/.gitkeep`은 남김(3d·utilities와 같음).
- `market.json`: doc_scan 항목의 version만 2.0.0.
- 문서(내 앱을 말하는 줄만): `agent-docs/{app-overview, app-placement, architecture, gui-runtime-status, new-app-guidelines, native-apps}.md`, `agent-docs/templates/README.md`, `APP_TEST_LIST.md`.
- 패키징 스크립트·CI·`dev-tools` 변경 없음. Vite dev 포트 1441.

## 병합 때 겹칠 곳 (subtitle_qc, rigreader와)

- `rust/Cargo.toml` members: 모두 남기기. lock 두 개는 손으로 풀지 말고 `pnpm install` + `cargo build`로 다시 생성.
- `agent-docs/app-placement.md`: 원래 `| rigreader_vectorizer, doc_scan | 2 | … |` 한 줄을 `rigreader_vectorizer`(2) 줄 + `doc_scan`(3) 줄로 나눔.
- `agent-docs/gui-runtime-status.md`: Full GUI를 4→3으로, 목록에서 `doc_scan`만 뺌. 셋을 다 합치면 Qt 앱 수·목록과 "all 4 Qt apps inherit BaseAppWindow" 줄을 한 번 더 손봐야 함.
- `agent-docs/new-app-guidelines.md`, `templates/README.md`: `full` 참조 파일을 `ai/_engine/features/ai/marigold_pbr_qt_app.py`로 바꿈(subtitle_qc·rigreader를 가리키면 안 됨).
- `agent-docs/architecture.md`: "`ai`, `image`, `document`처럼"에서 `document`를 뺌. `image`도 파이썬 앱이 없어지면 같이 빼야 함.
- `agent-docs/native-apps.md`: 맨 끝에 "## Document Scanner" 절 추가(형제도 끝에 붙이면 둘 다 남기기).
- 합친 뒤 `python .github/scripts/package_apps.py --sync-registry-only`로 `market.json` 확인.

## 다시 돌리는 법 (`doc_scan-tools/`)

사진은 저장하지 않았음. 시드가 고정이라 다시 만들어짐. `<T>` = 이 폴더, `<W>` = 새 임시 폴더, `<repo>` = 체크아웃. Python 3.12 + opencv, numpy, Pillow. Git Bash 기준.

```
export PYTHONUTF8=1
python <T>/make_photos.py <W>/photos                 # 조정에 쓴 23장
python <T>/make_random.py <W>/heldout 60 7           # 1차 검증 60장(이후 상수 2개 조정에 사용)
python <T>/make_random.py <W>/heldout2 60 31         # 조정에 안 쓴 60장
python <T>/py_detect.py <W>/photos                   # 1.0.3 검출 → py_corners.json
cd <repo>/rust && DOCSCAN_PHOTOS=<W>/photos cargo test -p doc_scan --release detect_photos -- --ignored --nocapture
python <T>/score.py <W>/photos <W>/photos/py_corners.json <W>/photos/rs_corners.json
python <T>/repro_bugs.py                              # 1.0.3 버그 재현
python <T>/blend_ref.py                               # 서명 혼합 기준 픽셀(테스트에 박아 둔 값)
node <T>/e2e/e2e.mjs <zip 푼 폴더> <W>/run-ko <W>/photos ko 9461   # <W>/run-ko 는 지우고 다시 만듦
node <T>/e2e/e2e.mjs <zip 푼 폴더> <W>/run-en <W>/photos en 9471
pwsh <T>/e2e/capture-with-args.ps1 -Exe <exe> -Out x.png -ArgumentList <그림> -Env @{...}
```

## CDP 시험 때 알게 된 것

- 이 PC에는 Windows 예약 포트 범위가 있다(`netsh int ipv4 show excludedportrange protocol=tcp`, 11-30에 9290–9389). 그 안의 포트를 `--remote-debugging-port`에 주면 앱은 뜨는데 포트만 조용히 안 열린다. versus_up이 쓴 9341·9351이 그 범위 안이라 그 스크립트를 다시 돌릴 때는 포트를 바꿔야 할 수 있다.
- `--remote-debugging-port=0`이면 실제 포트가 `%LOCALAPPDATA%\<identifier>\EBWebView\DevToolsActivePort`에 적힌다.

## 상태: 완료 (커밋 `7f836d4` 트리에서 확인)

- `cargo test --workspace`: 154 통과, 6 ignored (doc_scan 26 + 평가용 1 ignored). `cargo clippy -p doc_scan --all-targets` 경고 0.
- `./rust/build.ps1` 전체: 5개 앱 자가 테스트 통과, doc_scan.exe 4.3 MB.
- `validate_apps.py` 0/0, `check-gui-theme-contract.py` 0, `package_apps.py` + `--check-only` 일치, 작업 트리 깨끗함.
- `dist/doc_scan.zip`(exe·manifest·manual·아이콘)을 푼 exe로 CDP 시험 ko 18/18, en 18/18, 페이지 오류 0, 로그 전부 CTXLOG1. 파일 창·폴더 열기는 `window.fetch`에서 대신 답함(가짜 명령으로 먼저 확인). `doc_scan-tools/e2e/`의 사본으로 돌린 결과.
- `capture-native-window.ps1`로 ko/en 빈 화면·파일 연 화면 확인.
- 모서리 검출(네 모서리가 모두 대각선의 1% 이내인 장수, 합성 사진): 조정용 23장 1.0.3 15 / 2.0 22. 1차 검증 60장 26 / 52 → 그 결과를 보고 상수 2개 조정 후 56. 조정에 안 쓴 60장(seed 31) 29 / 54. 143장 중 1.0.3만 맞힌 것 2장(강한 그늘).
- 확인 못 함: 실제 사진, 실제 허브 설치, OS 파일 창·탐색기·OS 끌어 놓기(`tauri://drag-drop` 이벤트로 대신함), 다중 모니터·배율 복원, CI.
- 시험 실행으로 `%LOCALAPPDATA%\app.contextup.doc-scan`(WebView2 캐시)이 생김.
