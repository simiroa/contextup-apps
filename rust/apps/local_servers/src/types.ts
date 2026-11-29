// The shapes the Rust side sends (see src-tauri/src/view.rs and model.rs).

export type Message =
  | { code: 'already_starting' | 'no_command' | 'comfy_no_path' | 'comfy_no_python' | 'name_required' | 'no_log' }
  | { code: 'exited_early'; exit: number | null }
  | { code: 'port_in_use'; port: number; who: string }
  | { code: 'port_reserved' | 'port_blocked'; port: number }
  | { code: 'comfy_path_missing' | 'folder_missing'; path: string }
  | { code: 'comfy_no_main'; base: string; nested: string }
  | { code: 'failed'; error: string };

export type Server = {
  key: string;
  pid: number;
  port: number;
  /** Creation time as text: it does not fit a JavaScript number. */
  created: string;
  label: string;
  name: string;
  exe: string;
  command: string;
  folder: string;
  url: string;
  lan_url: string | null;
  is_web: boolean;
  is_page: boolean;
  probing: boolean;
  can_pin: boolean;
  launched: boolean;
};

export type EntryState = 'running' | 'starting' | 'stopped' | 'failed' | 'unconfigured';

export type EntryRow = {
  id: string;
  name: string;
  state: EntryState;
  message: Message | null;
  preset: boolean;
  customized: boolean;
  has_log: boolean;
  expected_port: number;
  ports: number[];
  launched: boolean;
  url: string | null;
  lan_url: string | null;
  web: boolean;
  folder: string;
  outside: Server[];
};

export type Snapshot = { entries: EntryRow[]; servers: Server[]; pages: number; total: number };

/** The stored entry, as the add and edit dialogs read and write it. */
export type Entry = {
  id: string;
  name: string;
  command: string;
  cwd: string;
  port: number;
  match: string[];
  preset: string;
  customized: boolean;
};

export type Plan =
  | { action: 'open' }
  | { action: 'start'; port: number | null }
  | { action: 'conflict'; port: number; alternative: number | null; holder: Server | null; has_placeholder: boolean }
  | { action: 'unavailable'; alternative: number | null; message: Message; has_placeholder: boolean }
  | { action: 'cannot'; message: Message };

export type AppInfo = { version: string; lang: string | null; manual: string; load_error: string | null };
