// The shapes the Rust commands exchange (src-tauri/src).

export type FileEntry = { path: string; name: string; psd: boolean };

export type Preset = 'logo' | 'photo' | 'lineart' | 'pixel';

export type TraceSettings = {
  preset: Preset;
  speckle: number;
  color_precision: number;
  layer_difference: number;
  corner_threshold: number;
  curve: 'spline' | 'polygon' | 'pixel';
  threshold: number;
};

export type Options = {
  trace: TraceSettings;
  remove_background: boolean;
  tolerance: number;
  png_layers: boolean;
  svg_layers: boolean;
  combined_svg: boolean;
  rig: boolean;
};

export type Settings = { options: Options; output_dir: string; custom_output: boolean };

export type AppInfo = {
  version: string;
  lang: string | null;
  manual: string;
  files: FileEntry[];
  extensions: string[];
  presets: { preset: Preset; settings: TraceSettings }[];
  settings: Settings;
};

export type TreeNode = {
  id: number;
  name: string;
  kind: 'group' | 'pixels' | 'text' | 'smart_object' | 'shape' | 'adjustment' | 'empty';
  visible: boolean;
  clipping: boolean;
  enabled: boolean;
  children: TreeNode[];
};

export type Tree = { width: number; height: number; flat: boolean; nodes: TreeNode[]; selected: number[] };

export type AppError = { code: string; detail: string };

export type Marker = { x: number; y: number; name: string; label: string | null };

export type PreviewResult = {
  generation: number;
  width: number;
  height: number;
  original: string;
  svg: string;
  paths: number;
  layers: number;
  markers: Marker[];
  no_background: boolean;
  reduced: boolean;
};

export type Warning =
  | { kind: 'no_background' }
  | { kind: 'effects'; count: number }
  | { kind: 'blend_modes'; count: number }
  | { kind: 'skipped'; count: number };

export type JobEvent =
  | { type: 'started'; path: string; index: number; total: number }
  | { type: 'progress'; path: string; overall: number; layer: string }
  | { type: 'done'; path: string; folder: string; layers: number; warnings: Warning[] }
  | { type: 'failed'; path: string; error: AppError }
  | { type: 'cancelled'; path: string };

export type Summary = { done: number; failed: number; total: number; cancelled: boolean };

/** What the app keeps per opened file. */
export type Opened = {
  tree?: Tree;
  error?: AppError;
  checked: Set<number>;
  collapsed: Set<number>;
  focus: number | null;
};
