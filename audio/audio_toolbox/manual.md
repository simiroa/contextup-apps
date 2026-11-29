# Audio Toolbox

`Audio Toolbox`는 AI 음원 분리 전용 작업창입니다. 왼쪽은 입력 목록과 미디어 미리보기, 오른쪽은 분리 설정과 출력 설정으로 나뉩니다.

## 지원 작업

- `Extract Voice (AI)`: 보컬만 분리합니다.
- `Extract BGM (AI)`: 보컬을 뺀 반주를 분리합니다.

볼륨 정규화, 음질 향상, 오디오 추출은 허브 내장 **Video Toolkit**, 포맷 변환과 압축은 허브 내장 **Convert Anything**에서 합니다.

## UI 구성

- 입력 파일은 왼쪽 `Queued audio` 목록에 표시됩니다.
- 선택한 파일은 왼쪽 위 `Selected audio`에서 재생해 확인할 수 있습니다.
- 작업 종류, 분리 모델, 스템 모드, 청크 길이는 오른쪽 `Task settings`에서 고릅니다.
- `Task settings`에서 `Trim selection`을 켜면 지정한 구간만 분리합니다.
- 출력 위치와 포맷(wav, flac, mp3, m4a)은 창 맨 아래 `Run task` 왼쪽의 출력 버튼(예: `→ Next to source · WAV`)을 눌러 바꿉니다.
- 진행 상태와 대기 중인 파일 수는 창 아래쪽 왼쪽에 표시됩니다.

## 출력 위치

출력 버튼을 누르면 메뉴에서 고릅니다.

- `Next to source`: 원본 파일과 같은 위치
- `Separated_Audio folder`: 원본 옆 `Separated_Audio` 하위 폴더
- `Choose folder…`: 사용자가 고른 폴더 (고른 폴더는 메뉴에 남아 다시 고를 수 있습니다)
- `Open output folder`: 지금 설정된 출력 폴더를 엽니다

## 사용 방법

1. 오디오 파일을 앱에 전달하거나 목록에 추가합니다.
2. 작업 종류를 선택합니다.
3. 모델과 출력 포맷을 고릅니다.
4. 출력 폴더 모드를 선택합니다.
5. 창 오른쪽 아래 `Run task`를 눌러 실행합니다.

## 참고

- 분리는 `audio-separator`를 사용하고, 설치돼 있으면 `demucs`를 대체 경로로 씁니다.
- 구간 자르기에는 `ffmpeg`가 필요합니다.
- 첫 실행 때 분리 모델을 내려받으므로 시간이 걸립니다.
