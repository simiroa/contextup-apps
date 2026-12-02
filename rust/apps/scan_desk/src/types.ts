// What the Rust side sends (src-tauri/src/model.rs and desk.rs).
export type Point = [number, number];
export type Quad = [Point, Point, Point, Point];

export type Fix = {
  raw: boolean;
  corners: Quad;
  quarterTurns: number;
  grayscale: boolean;
  split: 'auto' | 'one' | 'two';
  splitX: number;
  rightFirst: boolean;
};

export type Problem = { kind: string; detail: string };
export type Part = { file: string; flags: string[]; other: boolean };

export type Page = {
  id: number;
  source: string;
  pdfPage: number | null;
  prepared: boolean;
  seen: { cornersFound: boolean; oneSide: boolean; two: boolean; maybeTwo: boolean };
  fix: Fix;
  status: 'waiting' | 'reading' | 'done' | 'failed';
  parts: Part[];
  flags: string[];
  reviewed: boolean;
  error: Problem | null;
  seconds: number;
  revision: number;
};

export type Job = { id: string; name: string; output: string; pages: Page[] };

export type Engine = { kind: 'ollama' | 'openai' | 'windows' | 'ppocr'; model: string; url: string };
export type Settings = { engine: Engine; second: Engine | null };
export type Health = { problem: Problem | null; models: string[] };

export type View = {
  job: Job | null;
  jobs: { id: string; name: string; pages: number }[];
  settings: Settings;
  running: boolean;
  secondsLeft: number | null;
  placement: 'gpu' | 'part' | 'cpu' | null;
  problem: Problem | null;
  tidying: boolean;
};

export type Offer = {
  id: 'ppocr' | 'structure' | 'paddleocr_vl' | 'qwen4b' | 'qwen9b' | 'windows';
  kind: Engine['kind'];
  model: string;
  size: number;
  addon: boolean;
  installed: boolean;
  unavailable: Problem | null;
};
export type Download = { id: string; done: number; total: number; finished: boolean; problem: Problem | null };

export const needsCheck = (p: Page) => p.status === 'done' && !p.reviewed && (p.flags.length > 0 || p.parts.some((x) => x.flags.length > 0));

export const splits = (p: Page) => (p.fix.split === 'auto' ? p.seen.two : p.fix.split === 'two');

/** The model to offer first: qwen reads Korean pages best of those measured; the larger tag sorts last. */
export function preferred(models: string[], kind: Engine['kind']): string {
  if (kind === 'ppocr') return models[0] ?? 'ko';
  if (kind === 'windows') return models.find((m) => m.startsWith('ko')) ?? models[0] ?? '';
  const qwen = models.filter((m) => /qwen/i.test(m));
  return qwen[qwen.length - 1] ?? models.find((m) => !/translate/i.test(m)) ?? models[0] ?? '';
}
