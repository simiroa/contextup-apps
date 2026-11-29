// UI text in the hub's language (CTX_LANG). Titles of other programs' pages and their errors stay
// as they are.
import type { EntryState, Message } from './types';

const en = {
  title: 'Local Servers',
  pinned: 'Pinned',
  add: 'Add…',
  noEntries: 'Nothing pinned. Right-click a server below and choose Pin, or use Add.',
  running: 'Running',
  count: (pages: number, total: number) => `${pages} pages · ${total} ports`,
  allPorts: 'All ports',
  allPortsHint: 'Also show background programs and ports that are not web pages.',
  refresh: 'Refresh',
  colName: 'Name',
  colPort: 'Port',
  colProcess: 'Process',
  noPages: 'No local web pages right now. Turn on All ports to see everything that is listening.',
  nothingListening: 'Nothing else is listening on this PC.',
  scanning: 'Scanning ports…',
  states: {
    running: 'Running',
    starting: 'Starting…',
    stopped: 'Stopped',
    failed: 'Failed to start',
    unconfigured: 'Not set up',
  } as Record<EntryState, string>,
  runningDetail: (ports: string, moved: string, where: string, url: string) =>
    `Running on port ${ports}${moved} · ${where} · ${url}`,
  expected: (port: number) => ` (expected ${port})`,
  startedHere: 'started here',
  startedElsewhere: 'started elsewhere',
  log: 'Log',
  open: 'Open',
  start: 'Start',
  stop: 'Stop',
  more: 'More',
  copyUrl: 'Copy URL',
  copyLanUrl: 'Copy LAN URL',
  openFolder: 'Open folder',
  edit: 'Edit…',
  resetPreset: 'Reset to hub settings',
  remove: 'Remove',
  openInBrowser: 'Open in browser',
  copyCommand: 'Copy command line',
  pin: 'Pin…',
  stopProcess: 'Stop process…',
  notWeb: 'Not a web page',
  notAnswering: (port: number) => `Port ${port} did not answer as a web page.`,
  addTitle: 'Add server',
  pinTitle: 'Pin server',
  editTitle: (name: string) => `Edit ${name}`,
  name: 'Name',
  command: 'Start command',
  commandPlaceholder: 'e.g. npm run dev -- --port {port}',
  commandHint:
    '{port} is replaced by the port when the app starts it, so it can move to a free port if this one is taken.',
  folder: 'Working folder',
  browse: 'Browse…',
  port: 'Port',
  anyPort: 'Any',
  match: 'Recognise by',
  matchPlaceholder: 'Empty: recognise by working folder',
  matchHint:
    "Text that must appear in the server's folder, program path or command line (separate several with ;). This is how a server started elsewhere is still matched to this entry.",
  cancel: 'Cancel',
  save: 'Save',
  close: 'Close',
  ok: 'OK',
  logTitle: (name: string) => `${name} log`,
  emptyLog: '(empty)',
  openLogFile: 'Open log file',
  confirmStop: (lines: string, count: number) =>
    count > 1
      ? `These servers were not started from Local Servers. Stop these processes?\n\n${lines}\n\nOnly these processes are stopped. Unsaved work in them is lost.`
      : `This server was not started from Local Servers. Stop this process?\n\n${lines}\n\nOnly this process is stopped. Unsaved work in it is lost.`,
  confirmStopButton: 'Stop process',
  unknownProcess: 'unknown',
  conflict: (port: number, who: string) => `Port ${port} is already in use by:\n${who}`,
  anotherProgram: 'another program',
  stopAndStart: (name: string) => `Stop it and start ${name}`,
  startOnPort: (port: number) => `Start on port ${port}`,
  placeholderHint: 'Add {port} to the start command (Edit) to let it move to a free port.',
  removeConfirm: (name: string) => `Remove ${name} from Pinned? A running server keeps running.`,
  starting: (name: string, port: number | null) => (port ? `Starting ${name} on port ${port}…` : `Starting ${name}…`),
  runningAt: (name: string, url: string) => `${name} is running at ${url}`,
  failedStatus: (name: string, why: string) => `${name} failed to start. ${why} See Log.`,
  stopping: (name: string) => `Stopping ${name}…`,
  stopped: (name: string) => `Stopped ${name}.`,
  couldNotStop: (name: string, pids: string) =>
    `Could not stop ${name} (PID ${pids}). It may need administrator rights.`,
  couldNotStart: (why: string) => `Could not start:\n${why}`,
  couldNotOpen: (why: string) => `Could not open: ${why}`,
  scanFailed: (why: string) => `Could not read the port list: ${why}`,
  loadFailed: (why: string) => `Could not read local_servers.json: ${why}`,
  message: (m: Message): string => {
    switch (m.code) {
      case 'already_starting':
        return 'It is already starting.';
      case 'no_command':
        return 'This entry has no start command.';
      case 'exited_early':
        return `Exited before it started listening (code ${m.exit ?? '?'}).`;
      case 'port_in_use':
        return `Port ${m.port} is in use by ${m.who}.`;
      case 'port_reserved':
        return `Windows has reserved port ${m.port} (Hyper-V, WSL or Docker), so nothing can listen on it.`;
      case 'port_blocked':
        return `Port ${m.port} cannot be opened right now.`;
      case 'comfy_no_path':
        return 'No ComfyUI path is set. Set it in ContextUp settings, or edit this entry.';
      case 'comfy_path_missing':
        return `ComfyUI path not found: ${m.path}`;
      case 'comfy_no_main':
        return `main.py was not found in ${m.base} or ${m.nested}.`;
      case 'comfy_no_python':
        return 'No Python environment found next to ComfyUI (python_embeded, venv, .venv, or conda). Edit this entry to set the Python command.';
      case 'name_required':
        return 'Give the entry a name.';
      case 'folder_missing':
        return `Folder not found: ${m.path}`;
      case 'no_log':
        return 'There is no log yet.';
      case 'failed':
        return m.error;
    }
  },
};

const ko: typeof en = {
  title: '로컬 서버',
  pinned: '고정한 서버',
  add: '추가…',
  noEntries: '고정한 서버가 없습니다. 아래 목록에서 우클릭해 "고정"을 고르거나 "추가"를 누르세요.',
  running: '실행 중',
  count: (pages, total) => `웹 페이지 ${pages}개 · 포트 ${total}개`,
  allPorts: '모든 포트',
  allPortsHint: '백그라운드 프로그램과 웹 페이지가 아닌 포트도 보여 줍니다.',
  refresh: '새로 고침',
  colName: '이름',
  colPort: '포트',
  colProcess: '프로세스',
  noPages: '지금은 로컬 웹 페이지가 없습니다. 듣고 있는 포트를 모두 보려면 "모든 포트"를 켜세요.',
  nothingListening: '이 PC에서 따로 듣고 있는 포트가 없습니다.',
  scanning: '포트를 확인하는 중…',
  states: {
    running: '실행 중',
    starting: '시작 중…',
    stopped: '꺼짐',
    failed: '시작 실패',
    unconfigured: '설정 안 됨',
  },
  runningDetail: (ports, moved, where, url) => `실행 중 · 포트 ${ports}${moved} · ${where} · ${url}`,
  expected: (port) => ` (정한 포트 ${port})`,
  startedHere: '여기서 시작함',
  startedElsewhere: '다른 곳에서 시작함',
  log: '로그',
  open: '열기',
  start: '시작',
  stop: '중지',
  more: '더 보기',
  copyUrl: 'URL 복사',
  copyLanUrl: 'LAN URL 복사',
  openFolder: '폴더 열기',
  edit: '편집…',
  resetPreset: '허브 설정으로 되돌리기',
  remove: '제거',
  openInBrowser: '브라우저에서 열기',
  copyCommand: '명령줄 복사',
  pin: '고정…',
  stopProcess: '프로세스 종료…',
  notWeb: '웹 페이지가 아닙니다',
  notAnswering: (port) => `포트 ${port}은(는) 웹 페이지로 응답하지 않았습니다.`,
  addTitle: '서버 추가',
  pinTitle: '서버 고정',
  editTitle: (name) => `${name} 편집`,
  name: '이름',
  command: '시작 명령',
  commandPlaceholder: '예: npm run dev -- --port {port}',
  commandHint: '시작할 때 {port} 자리에 포트 번호가 들어갑니다. 이 포트가 쓰이고 있으면 빈 포트로 옮겨 시작할 수 있습니다.',
  folder: '작업 폴더',
  browse: '찾아보기…',
  port: '포트',
  anyPort: '아무 포트',
  match: '알아보는 글자',
  matchPlaceholder: '비워 두면 작업 폴더로 알아봅니다',
  matchHint:
    '서버의 폴더, 실행 파일 경로, 명령줄에 들어 있어야 하는 글자입니다(여러 개는 ;로 구분). 다른 곳에서 띄운 서버도 이것으로 같은 항목으로 알아봅니다.',
  cancel: '취소',
  save: '저장',
  close: '닫기',
  ok: '확인',
  logTitle: (name) => `${name} 로그`,
  emptyLog: '(비어 있음)',
  openLogFile: '로그 파일 열기',
  confirmStop: (lines, count) =>
    count > 1
      ? `로컬 서버에서 시작한 서버가 아닙니다. 아래 프로세스 ${count}개를 종료할까요?\n\n${lines}\n\n목록의 프로세스만 종료합니다. 저장하지 않은 작업은 사라집니다.`
      : `로컬 서버에서 시작한 서버가 아닙니다. 이 프로세스를 종료할까요?\n\n${lines}\n\n이 프로세스 하나만 종료합니다. 저장하지 않은 작업은 사라집니다.`,
  confirmStopButton: '프로세스 종료',
  unknownProcess: '알 수 없음',
  conflict: (port, who) => `포트 ${port}을(를) 이미 쓰고 있습니다:\n${who}`,
  anotherProgram: '다른 프로그램',
  stopAndStart: (name) => `끄고 ${name} 시작`,
  startOnPort: (port) => `포트 ${port}(으)로 시작`,
  placeholderHint: '빈 포트로 옮겨 시작하려면 편집에서 시작 명령에 {port}를 넣으세요.',
  removeConfirm: (name) => `${name}을(를) 고정에서 제거할까요? 실행 중인 서버는 계속 돕니다.`,
  starting: (name, port) => (port ? `${name} 시작 중… (포트 ${port})` : `${name} 시작 중…`),
  runningAt: (name, url) => `${name} 실행 중: ${url}`,
  failedStatus: (name, why) => `${name} 시작에 실패했습니다. ${why} 로그를 확인하세요.`,
  stopping: (name) => `${name} 중지 중…`,
  stopped: (name) => `${name}을(를) 중지했습니다.`,
  couldNotStop: (name, pids) => `${name}을(를) 중지하지 못했습니다(PID ${pids}). 관리자 권한이 필요할 수 있습니다.`,
  couldNotStart: (why) => `시작하지 못했습니다:\n${why}`,
  couldNotOpen: (why) => `열지 못했습니다: ${why}`,
  scanFailed: (why) => `포트 목록을 읽지 못했습니다: ${why}`,
  loadFailed: (why) => `local_servers.json을 읽지 못했습니다: ${why}`,
  message: (m) => {
    switch (m.code) {
      case 'already_starting':
        return '이미 시작하는 중입니다.';
      case 'no_command':
        return '시작 명령이 없습니다.';
      case 'exited_early':
        return `포트를 열기 전에 종료됐습니다(코드 ${m.exit ?? '?'}).`;
      case 'port_in_use':
        return `포트 ${m.port}을(를) ${m.who}이(가) 쓰고 있습니다.`;
      case 'port_reserved':
        return `Windows가 포트 ${m.port}을(를) 예약해 두어(Hyper-V, WSL, Docker) 열 수 없습니다.`;
      case 'port_blocked':
        return `지금은 포트 ${m.port}을(를) 열 수 없습니다.`;
      case 'comfy_no_path':
        return 'ComfyUI 경로가 없습니다. ContextUp 설정에서 지정하거나 이 항목을 편집하세요.';
      case 'comfy_path_missing':
        return `ComfyUI 경로를 찾을 수 없습니다: ${m.path}`;
      case 'comfy_no_main':
        return `${m.base} 또는 ${m.nested}에 main.py가 없습니다.`;
      case 'comfy_no_python':
        return 'ComfyUI 옆에 Python 환경(python_embeded, venv, .venv, conda)이 없습니다. 이 항목을 편집해 Python 명령을 지정하세요.';
      case 'name_required':
        return '항목 이름을 입력하세요.';
      case 'folder_missing':
        return `폴더를 찾을 수 없습니다: ${m.path}`;
      case 'no_log':
        return '아직 로그가 없습니다.';
      case 'failed':
        return m.error;
    }
  },
};

export type Strings = typeof en;

export function stringsFor(lang: string | null | undefined): Strings {
  return (lang ?? '').toLowerCase().startsWith('ko') ? ko : en;
}
