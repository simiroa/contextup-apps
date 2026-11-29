# Video Downloader (영상 다운로드)

## 소개
YouTube, Vimeo, X(Twitter) 등 yt-dlp가 지원하는 사이트의 영상과 오디오를 URL로 내려받습니다.

## 사용법

1. 트레이/메뉴에서 **Video Downloader** 실행
2. 영상 URL을 붙여넣고 **Analyze**
3. 옵션 선택:
   - **Format**: Best Video+Audio, 4K, 1080p, 720p, Audio Only (MP3), Audio Only (M4A)
   - **Download subtitles**: 영어·한국어 자막(올린 자막이 없으면 자동 생성 자막)
4. **Download** 클릭. 여러 개를 연달아 넣으면 큐에서 차례로 받습니다.

플레이리스트 링크는 분석은 빠르게 끝나고, 다운로드하면 목록 전체를 받습니다.

## 저장 위치
- 기본: 사용자 `Downloads` 폴더
- 창 아래쪽 **Download** 버튼 왼쪽의 저장 위치 버튼에서 바꿀 수 있습니다. 누르면 나오는 메뉴에서 **Choose folder…** 로 폴더를 고르고, **Open output folder** 로 그 폴더를 엽니다.

## 다운로드 엔진
- 처음 열 때 공식 릴리즈에서 **yt-dlp.exe**와 **Deno**를 받아 ContextUp `Externals\yt-dlp`, `Externals\deno`에 둡니다. 둘 다 같은 릴리즈에 공개된 SHA-256 값과 맞을 때만 설치합니다.
- yt-dlp는 하루에 한 번까지 스스로 업데이트합니다(`yt-dlp -U`). 오프라인이면 건너뛰고 기존 버전으로 받습니다.
- Deno는 YouTube가 요구하는 JavaScript 실행기입니다. 설치에 실패하면 다른 사이트는 그대로 되고 YouTube만 실패할 수 있습니다.

## 의존성
- FFmpeg: 영상·음성 합치기, MP3/M4A 변환. ContextUp에 설정된 FFmpeg를 쓰고, 없으면 PATH에서 찾습니다.
