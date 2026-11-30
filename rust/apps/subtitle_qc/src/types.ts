// The shapes the Rust side sends (see src-tauri/src/workspace.rs and main.rs).
export type Format = 'srt' | 'vtt' | 'txt';
export type Status = 'queued' | 'generating' | 'review_ready' | 'approved' | 'needs_retry' | 'failed' | 'no_speech';

export type Segment = {
  segment_id: number;
  start: number;
  end: number;
  text: string;
  is_generated: boolean;
  review_flags: string[];
};

export type View = {
  path: string;
  name: string;
  folder: string;
  audio: boolean;
  direct: boolean;
  status: Status;
  confidence: string;
  issues: { segment: number; flag: string }[];
  segments: Segment[];
  text: string;
  language: string;
  language_probability: number;
  summary: string;
  offset_ms: number;
  dirty: boolean;
  outputs: string[];
  session_problem: { kind: string; detail: string } | null;
};

export type Settings = {
  model: string;
  task: string;
  language: string;
  use_gpu: boolean;
  output_formats: Format[];
  output_dir: string;
  open_folder_after_run: boolean;
  save_session: boolean;
  ollama_url: string;
  ollama_model: string;
};

export type ModelInfo = { id: string; size: number; installed: boolean };

export type AppInfo = {
  version: string;
  lang: string | null;
  manual: string;
  files: string[];
  extensions: string[];
  models: ModelInfo[];
  model_folder: string;
  gpu_backend: string;
  cpu_supported: boolean;
  has_ffmpeg: boolean;
  settings: Settings;
};

export type Failure = { code: string; detail: string };

export type Outcome = { view: View; written: string[]; write_error: string | null; fell_back_to_cpu: boolean };

export type JobEvent = { path: string } & (
  | { stage: 'download'; done: number; total: number }
  | { stage: 'decode' }
  | { stage: 'transcribe'; fraction: number }
  | { stage: 'save' }
);

/** One recording in the list. */
export type Item = {
  path: string;
  view: View;
  generating: boolean;
  error: string;
};

export function isFailure(value: unknown): value is Failure {
  return typeof value === 'object' && value !== null && 'code' in value && 'detail' in value;
}

export const fileName = (path: string) => path.replace(/^.*[\\/]/, '');

export function parentOf(path: string) {
  const parent = path.replace(/[\\/][^\\/]*$/, '');
  return parent.endsWith(':') ? `${parent}\\` : parent;
}

/** 00:01:02.500 */
export function clock(seconds: number, millis = true) {
  const ms = Math.max(0, Math.round((Number.isFinite(seconds) ? seconds : 0) * 1000));
  const two = (n: number) => String(n).padStart(2, '0');
  const base = `${two(Math.floor(ms / 3_600_000))}:${two(Math.floor(ms / 60_000) % 60)}:${two(Math.floor(ms / 1000) % 60)}`;
  return millis ? `${base}.${String(ms % 1000).padStart(3, '0')}` : base;
}

export function megabytes(bytes: number) {
  return bytes >= 1e9 ? `${(bytes / 1073741824).toFixed(1)} GB` : `${Math.round(bytes / 1048576)} MB`;
}

export const LANGUAGES: [string, string, string][] = [
  ['Auto', 'Auto', '자동'],
  ['ko', 'Korean', '한국어'],
  ['en', 'English', '영어'],
  ['ja', 'Japanese', '일본어'],
  ['zh', 'Chinese', '중국어'],
  ['es', 'Spanish', '스페인어'],
  ['fr', 'French', '프랑스어'],
  ['de', 'German', '독일어'],
  ['ru', 'Russian', '러시아어'],
  ['it', 'Italian', '이탈리아어'],
];
