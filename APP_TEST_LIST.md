# contextup-apps 통합 테스트 리스트

이 문서는 저장소(`contextup-apps`)에 있는 11개 앱의 리스트입니다. 각 앱의 작동 여부를 테스트하고 상태를 기록하기 위해 작성되었습니다. 이름·설명·모드의 기준은 각 앱의 `manifest.json`입니다.

## 📋 테스트 방법
1. 허브(ContextUp)에서 앱을 실행하거나, 허브 체크아웃의 `Runtimes\Shared`를 잡은 상태로 앱 폴더의 `main.py`를 실행합니다. Rust 앱은 `rust/build.ps1 -App <id>`로 빌드한 exe를 실행합니다.
2. GUI가 정상적으로 출력되는지, 주요 기능이 작동하는지 확인합니다.
3. 테스트 결과를 **상태** 열에 기록합니다. (예: ✅ 정상, ❌ 오류, ⚠️ 부분작동)

---

## 🏗️ 3D Tools (3d)
| 앱 이름 (ID) | 실행 모드 | 설명 | 상태 |
| :--- | :--- | :--- | :--- |
| [Auto LOD](3d/auto_lod) (`auto_lod`) | GUI | 스케일·반복 횟수로 텍스처가 유지되는 LOD 메쉬 생성 | [ ] |

## 🤖 AI Tools (ai)
| 앱 이름 (ID) | 실행 모드 | 설명 | 상태 |
| :--- | :--- | :--- | :--- |
| [Marigold PBR](ai/marigold_pbr) (`marigold_pbr`) | GUI | 단일 이미지에서 Albedo, Normal, Depth 등 PBR 맵 생성 | [ ] |
| [Meeting Notes AI](ai/subtitle_qc) (`subtitle_qc`) | GUI | 음성·영상 자막 생성(whisper.cpp), 재생하며 검수, SRT/VTT/TXT 내보내기, Ollama 요약 | [ ] |

## ⚡ AI Lite (ai_lite)
| 앱 이름 (ID) | 실행 모드 | 설명 | 상태 |
| :--- | :--- | :--- | :--- |
| [VersusUp](ai_lite/versus_up) (`versus_up`) | GUI | 리뷰 사이트 형식의 제품 스펙 페이지와 용도별 점수 비교 (Rust + Tauri) | [ ] |

## 🔊 Audio Tools (audio)
| 앱 이름 (ID) | 실행 모드 | 설명 | 상태 |
| :--- | :--- | :--- | :--- |
| [Audio Toolbox](audio/audio_toolbox) (`audio_toolbox`) | GUI | AI 스템 분리: 오디오에서 보컬 또는 반주 추출 | [ ] |

## 📄 Document Tools (document)
| 앱 이름 (ID) | 실행 모드 | 설명 | 상태 |
| :--- | :--- | :--- | :--- |
| [Document Scanner](document/doc_scan) (`doc_scan`) | GUI | 문서 이미지 스캔 및 왜곡 보정 (Rust + Tauri) | [ ] |
| [Scan Desk](document/scan_desk) (`scan_desk`) | GUI | 여러 장의 스캔·PDF를 보정하고 로컬 OCR로 Markdown 생성 (Rust + Tauri) | [ ] |

## 🖼️ Image Tools (image)
| 앱 이름 (ID) | 실행 모드 | 설명 | 상태 |
| :--- | :--- | :--- | :--- |
| [Vectorizer](image/vectorizer) (`vectorizer`) | GUI (Rust + Tauri) | 이미지·PSD/PSB 레이어를 SVG/PNG로, 미리보기와 After Effects 리깅 내보내기 | [ ] |

## 🛠️ Utilities (utilities)
| 앱 이름 (ID) | 실행 모드 | 설명 | 상태 |
| :--- | :--- | :--- | :--- |
| [Local Servers](utilities/local_servers) (`local_servers`) | GUI | PC에서 실행 중인 웹 서버 목록, 한 번에 열기, 고정한 서버 시작/중지 (ComfyUI 포함) | [ ] |
| [Monitor Widget](utilities/monitor_widget) (`monitor_widget`) | GUI | 하드웨어·프로세스 사용량, 디스플레이 제어, 날씨를 보여주는 상시 위젯 (Rust + Tauri) | [ ] |
| [Video Downloader](utilities/youtube_downloader) (`youtube_downloader`) | GUI | yt-dlp로 비디오·재생목록·오디오·자막 다운로드 | [ ] |

---
*마지막 업데이트: 2026-12-21*
