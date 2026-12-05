export interface Strings {
  title: string;
  tabs: Record<string, string>;
  opacity: string;
  pin: string;
  collapse: string;
  expand: string;
  manual: string;
  close: string;
  hide: string;
  loading: string;
  refresh: string;
  cancel: string;
  confirm: string;
  // Dashboard
  cores: string;
  clock: string;
  cache: string;
  vram: string;
  power: string;
  fan: string;
  disks: string;
  read: string;
  write: string;
  active: string;
  network: string;
  down: string;
  up: string;
  session: string;
  uptime: string;
  noGpu: string;
  // Processes
  searchProc: string;
  procTotal: (n: number) => string;
  etwOn: string;
  etwOff: string;
  kill: string;
  suspend: string;
  resume: string;
  confirmProcTitle: string;
  confirmKill: (name: string, pid: number) => string;
  confirmSuspend: (name: string, pid: number) => string;
  confirmResume: (name: string, pid: number) => string;
  // Display
  brightness: string;
  ddcUnsupported: string;
  refreshRate: string;
  hdr: string;
  hdrUnsupported: string;
  nightMode: string;
  warmth: string;
  monitorOff: string;
  restoreDefaults: string;
  primary: string;
  restoreHint: string;
  // Weather
  feelsLike: string;
  humidity: string;
  wind: string;
  hourly: string;
  daily: string;
  changeCity: string;
  autoLocation: string;
  searchCityPlaceholder: string;
  noResults: string;
  good: string;
  moderate: string;
  bad: string;
  veryBad: string;
  // Ports
  searchPort: string;
  openBrowser: string;
  noPorts: string;
  // Cleanup
  scan: string;
  cleanSelected: string;
  cleaning: string;
  cleanupNames: Record<string, string>;
  cleanupDone: (freed: string, deleted: number, skipped: number) => string;
  // Speedtest
  startTest: string;
  stopTest: string;
  ping: string;
  download: string;
  upload: string;
  phaseLabels: Record<string, string>;
}

const KO: Strings = {
  title: 'Monitor Widget',
  tabs: {
    dashboard: '대시보드',
    processes: '프로세스',
    display: '디스플레이',
    weather: '날씨',
    ports: '포트',
    cleanup: '정리',
    speedtest: '속도',
  },
  opacity: '불투명도',
  pin: '항상 위',
  collapse: '접기',
  expand: '펼치기',
  manual: '매뉴얼',
  close: '종료',
  hide: '숨기기',
  loading: '불러오는 중…',
  refresh: '새로고침',
  cancel: '취소',
  confirm: '확인',
  cores: '코어',
  clock: '클럭',
  cache: '캐시',
  vram: 'VRAM',
  power: '전력',
  fan: '팬',
  disks: '디스크',
  read: '읽기',
  write: '쓰기',
  active: '활성',
  network: '네트워크',
  down: '수신',
  up: '송신',
  session: '누적',
  uptime: '가동',
  noGpu: 'GPU 정보 없음',
  searchProc: '프로세스 이름 또는 PID 검색…',
  procTotal: (n) => `전체 ${n}개`,
  etwOn: 'ETW 네트워크 활성',
  etwOff: 'ETW 비활성',
  kill: '종료',
  suspend: '일시중지',
  resume: '재개',
  confirmProcTitle: '프로세스 제어 확인',
  confirmKill: (name, pid) => `${name} (PID ${pid}) 프로세스를 강제 종료할까요?`,
  confirmSuspend: (name, pid) => `${name} (PID ${pid}) 프로세스를 일시 중지할까요?`,
  confirmResume: (name, pid) => `${name} (PID ${pid}) 프로세스를 재개할까요?`,
  brightness: '밝기 (DDC/CI)',
  ddcUnsupported: 'DDC/CI 미지원',
  refreshRate: '주사율',
  hdr: 'HDR',
  hdrUnsupported: '미지원',
  nightMode: '나이트 모드 (청색광 감소)',
  warmth: '색온도',
  monitorOff: '모니터 절전',
  restoreDefaults: '변경값 복원',
  primary: '주 모니터',
  restoreHint: '앱 종료 시 직접 변경한 밝기·주사율·나이트 모드가 자동 복원됩니다.',
  feelsLike: '체감',
  humidity: '습도',
  wind: '바람',
  hourly: '시간별 예보',
  daily: '주간 예보',
  changeCity: '지역 변경',
  autoLocation: '자동 위치',
  searchCityPlaceholder: '도시 이름 입력 (예: 서울, Busan, Tokyo)…',
  noResults: '검색 결과가 없습니다.',
  good: '좋음',
  moderate: '보통',
  bad: '나쁨',
  veryBad: '매우나쁨',
  searchPort: '포트 또는 프로세스 검색…',
  openBrowser: '열기',
  noPorts: '열린 TCP 포트가 없습니다.',
  scan: '다시 스캔',
  cleanSelected: '선택 항목 정리',
  cleaning: '정리 중…',
  cleanupNames: {
    user_temp: '사용자 임시 파일 (%TEMP%)',
    win_temp: 'Windows 임시 파일',
    shader_cache: 'GPU 셰이더 캐시 (NVIDIA / AMD / D3D)',
    crash_dumps: '크래시 덤프 / 미니덤프',
    win_logs: 'Windows 로그 (CBS / DISM)',
  },
  cleanupDone: (freed, deleted, skipped) => `${freed} 확보 (${deleted}개 삭제, ${skipped}개 건너뜀)`,
  startTest: '속도 측정 시작',
  stopTest: '중단',
  ping: '지연 (Ping)',
  download: '다운로드',
  upload: '업로드',
  phaseLabels: {
    idle: '측정 준비 완료 (Cloudflare 서버)',
    ping: '지연 시간 측정 중…',
    download: '다운로드 속도 측정 중…',
    upload: '업로드 속도 측정 중…',
    done: '측정 완료',
    cancelled: '측정이 중단되었습니다',
    error: '측정 오류',
  },
};

const EN: Strings = {
  title: 'Monitor Widget',
  tabs: {
    dashboard: 'Overview',
    processes: 'Processes',
    display: 'Display',
    weather: 'Weather',
    ports: 'Ports',
    cleanup: 'Cleanup',
    speedtest: 'Speed',
  },
  opacity: 'Opacity',
  pin: 'Always on top',
  collapse: 'Collapse',
  expand: 'Expand',
  manual: 'Manual',
  close: 'Quit',
  hide: 'Hide',
  loading: 'Loading…',
  refresh: 'Refresh',
  cancel: 'Cancel',
  confirm: 'Confirm',
  cores: 'Cores',
  clock: 'Clock',
  cache: 'Cache',
  vram: 'VRAM',
  power: 'Power',
  fan: 'Fan',
  disks: 'Disks',
  read: 'R',
  write: 'W',
  active: 'Act',
  network: 'Network',
  down: 'Down',
  up: 'Up',
  session: 'Session',
  uptime: 'Uptime',
  noGpu: 'No GPU detected',
  searchProc: 'Filter by name or PID…',
  procTotal: (n) => `${n} processes`,
  etwOn: 'ETW Net Active',
  etwOff: 'ETW Inactive',
  kill: 'Kill',
  suspend: 'Suspend',
  resume: 'Resume',
  confirmProcTitle: 'Confirm Process Action',
  confirmKill: (name, pid) => `Terminate ${name} (PID ${pid})?`,
  confirmSuspend: (name, pid) => `Suspend ${name} (PID ${pid})?`,
  confirmResume: (name, pid) => `Resume ${name} (PID ${pid})?`,
  brightness: 'Brightness (DDC/CI)',
  ddcUnsupported: 'DDC/CI not supported',
  refreshRate: 'Refresh Rate',
  hdr: 'HDR',
  hdrUnsupported: 'N/A',
  nightMode: 'Night Mode (Blue Light Filter)',
  warmth: 'Color Temp',
  monitorOff: 'Monitor Off',
  restoreDefaults: 'Restore Modified',
  primary: 'Primary',
  restoreHint: 'Modified brightness, refresh rate, and night mode are automatically restored on exit.',
  feelsLike: 'Feels',
  humidity: 'Humidity',
  wind: 'Wind',
  hourly: 'Hourly Forecast',
  daily: '7-Day Forecast',
  changeCity: 'Location',
  autoLocation: 'Auto IP',
  searchCityPlaceholder: 'Search city (e.g. Seoul, Tokyo, London)…',
  noResults: 'No matching cities.',
  good: 'Good',
  moderate: 'Moderate',
  bad: 'Poor',
  veryBad: 'Hazardous',
  searchPort: 'Filter port or process…',
  openBrowser: 'Open',
  noPorts: 'No listening TCP ports found.',
  scan: 'Rescan',
  cleanSelected: 'Clean Selected',
  cleaning: 'Cleaning…',
  cleanupNames: {
    user_temp: 'User Temp (%TEMP%)',
    win_temp: 'Windows Temp',
    shader_cache: 'GPU Shader Cache (NVIDIA / AMD / D3D)',
    crash_dumps: 'Crash Dumps / Minidumps',
    win_logs: 'Windows Logs (CBS / DISM)',
  },
  cleanupDone: (freed, deleted, skipped) => `Freed ${freed} (${deleted} deleted, ${skipped} skipped)`,
  startTest: 'Start Speed Test',
  stopTest: 'Cancel',
  ping: 'Ping',
  download: 'Download',
  upload: 'Upload',
  phaseLabels: {
    idle: 'Ready (Cloudflare edge)',
    ping: 'Measuring latency…',
    download: 'Testing download…',
    upload: 'Testing upload…',
    done: 'Completed',
    cancelled: 'Cancelled',
    error: 'Error',
  },
};

export function stringsFor(lang: string): Strings {
  return lang.toLowerCase().startsWith('ko') ? KO : EN;
}

export function wmoIcon(code: number): string {
  if (code === 0) return '☀';
  if (code <= 3) return '⛅';
  if (code <= 48) return '🌫';
  if (code <= 67) return '🌧';
  if (code <= 77) return '❄';
  if (code <= 82) return '🌦';
  if (code <= 86) return '🌨';
  return '⛈';
}

export function wmoLabel(code: number, ko: boolean): string {
  if (code === 0) return ko ? '맑음' : 'Clear';
  if (code <= 2) return ko ? '구름 조금' : 'Partly Cloudy';
  if (code === 3) return ko ? '흐림' : 'Overcast';
  if (code <= 48) return ko ? '안개' : 'Fog';
  if (code <= 57) return ko ? '이슬비' : 'Drizzle';
  if (code <= 67) return ko ? '비' : 'Rain';
  if (code <= 77) return ko ? '눈' : 'Snow';
  if (code <= 82) return ko ? '소나기' : 'Showers';
  if (code <= 86) return ko ? '눈보라' : 'Snow Showers';
  return ko ? '뇌우' : 'Thunderstorm';
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}
