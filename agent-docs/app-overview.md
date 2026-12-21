# App Overview

## 저장소 성격

이 저장소는 Contexthub용 미니앱 마켓 소스 저장소다. 각 앱은 특정 입력 파일이나 작업 흐름에 대응하는 소형 도구이며, 대부분 Rust + Tauri 앱이고, AI 모델이 핵심인 두 앱만 Python이다.

## 카테고리별 역할

- `3d`: 텍스처를 유지하는 LOD 메쉬 생성 (`auto_lod`)
- `ai`: 무거운 AI 모델 기반 도구. 단일 이미지 PBR 맵 생성(`marigold_pbr`), 회의 녹취·자막 검수·요약(`subtitle_qc`, 2.0.0부터 Rust + Tauri, whisper.cpp)
- `ai_lite`: 가벼운 AI를 붙일 수 있는 도구. 제품 스펙 비교(`versus_up`, 3.0.0부터 Rust + Tauri)
- `audio`: AI 보컬/반주 분리 (`audio_toolbox`; 정규화·트랙 조작은 SystemC `av_toolbox`)
- `document`: 문서 이미지 스캔/왜곡 보정(`doc_scan`, 2.0.0부터 Rust + Tauri), 여러 장 스캔을 OCR로 Markdown 화(`scan_desk`, Rust + Tauri) (문서 변환과 PDF merge/split 은 SystemC `pdf_toolkit`)
- `image`: 이미지·PSD 레이어를 SVG/PNG로 (`vectorizer`, Rust + Tauri; 범용 변환·Po2 는 SystemC `media_converter`, EXR 병합/분리는 `texture_toolkit`, 이미지 비교는 SystemC `image_compare`)
- `utilities`: 일반 생산성. 로컬 웹 서버 목록·시작/중지(`local_servers`), 상주 하드웨어 모니터(`monitor_widget`), 비디오 다운로드(`youtube_downloader`)

네이티브 흡수·제거 매트릭스는 `agent-docs/native-parity-and-removal.md` 를 본다.

## 앱의 공통 목적

각 앱은 Contexthub에서 다음 중 하나로 동작한다.

- GUI 앱으로 직접 실행
- 파일 확장자 기반 컨텍스트 메뉴 도구
- 별도 입력 없이 백그라운드/단독 실행되는 도구

## 공통 구성 파일

대부분의 앱 폴더는 다음 파일을 가진다.

- `manifest.json`: 앱 ID, 버전, 트리거, 실행 방식
- `main.py`: 실제 진입점 (파이썬 앱만. Rust 앱은 `native_build.exe`)
- `manual.md`: 허브에서 참조되는 사용 문서
- `icon.png` 또는 `icon.ico`: 마켓 표시 아이콘
- `requirements.txt`: 앱별 추가 의존성 (파이썬 앱만)

## 앱 목적을 파악할 때 우선 확인할 항목

- `manifest.json`의 `triggers.context_menu.extensions`
- `manifest.json`의 `execution.mode`, `working_directory`
- `main.py`가 `_engine`의 기능 스크립트를 `runpy`로 위임하는지 여부
- `manual.md`에 기록된 사용자 대상 기능 설명
