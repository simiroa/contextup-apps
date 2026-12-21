<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { open as openDialog } from '@tauri-apps/plugin-dialog';
  import { AppFrame, Button, Field, FileList, OutputButton, ProgressBar, Section } from '@contextup/web-shell';
  import { stringsFor, type Strings } from './strings';

  type FileEntry = { path: string; name: string };
  type AppInfo = { version: string; lang: string | null; manual: string; files: FileEntry[]; extensions: string[]; ratio: number; iterations: number; output_dir: string };
  type Warning =
    | { kind: 'missing_mtl'; name: string }
    | { kind: 'missing_texture'; name: string }
    | { kind: 'stalled'; level: number; triangles: number };
  type LodEvent =
    | { type: 'started'; path: string; index: number; total: number }
    | { type: 'progress'; path: string; overall: number }
    | { type: 'done'; path: string; folder: string; triangles: number[]; warnings: Warning[] }
    | { type: 'failed'; path: string; error: string }
    | { type: 'cancelled'; path: string };
  type Summary = { done: number; failed: number; total: number; cancelled: boolean };
  type Item = FileEntry & {
    state: 'ready' | 'waiting' | 'running' | 'done' | 'failed' | 'cancelled' | 'skipped';
    triangles?: number[];
    warnings?: Warning[];
    error?: string;
  };

  let t = $state<Strings>(stringsFor(null));
  let info = $state<AppInfo | null>(null);
  let items = $state<Item[]>([]);
  let selected = $state<string[]>([]);
  let ratio = $state<number | null>(0.5);
  let iterations = $state<number | null>(6);
  let place = $state<'source' | 'custom'>('source');
  let customDir = $state('');

  let running = $state(false);
  let cancelling = $state(false);
  let overall = $state(0);
  let status = $state('');
  /** The first folder the last run wrote, as the Python app opened it. */
  let lastFolder = $state('');

  const rows = $derived(items.map((i) => ({ key: i.path, name: i.name, title: i.path, note: note(i), tone: tone(i) })));
  // The empty list says how to add files; below it only the count.
  const hint = $derived(items.length ? t.selected(items.length) : '');

  function warningText(w: Warning) {
    if (w.kind === 'missing_texture') return t.missingTexture(w.name);
    if (w.kind === 'missing_mtl') return t.missingMtl(w.name);
    return t.stalled(w.level, w.triangles);
  }

  function note(item: Item) {
    switch (item.state) {
      case 'waiting':
        return t.waiting;
      case 'running':
        return t.working;
      case 'cancelled':
        return t.cancelled;
      case 'skipped':
        return t.notRun;
      case 'failed':
        return item.error ?? t.failedRun;
      case 'done': {
        const n = item.triangles ?? [];
        return [t.result(n.length, n[0] ?? 0, n[n.length - 1] ?? 0), ...(item.warnings ?? []).map(warningText)].join(' · ');
      }
      default:
        return '';
    }
  }

  function tone(item: Item) {
    if (item.state === 'failed') return 'error' as const;
    if (item.state === 'running') return 'accent' as const;
    if (item.state === 'done') return item.warnings?.some((w) => w.kind !== 'stalled') ? ('warning' as const) : ('success' as const);
    return 'muted' as const;
  }

  function addEntries(entries: FileEntry[]) {
    const known = new Set(items.map((i) => i.path.toLowerCase()));
    for (const entry of entries) {
      if (!known.has(entry.path.toLowerCase())) {
        known.add(entry.path.toLowerCase());
        items.push({ ...entry, state: 'ready' });
      }
    }
  }

  async function addPaths(paths: string[]) {
    addEntries(await invoke<FileEntry[]>('check_files', { paths }));
  }

  async function browse() {
    const picked = await openDialog({ multiple: true, title: t.pickTitle, filters: [{ name: t.filterName, extensions: info?.extensions ?? [] }] });
    if (picked) await addPaths(Array.isArray(picked) ? picked : [picked]);
  }

  function remove(keys: string[]) {
    const gone = new Set(keys);
    items = items.filter((i) => !gone.has(i.path));
  }

  function find(path: string) {
    return items.find((i) => i.path === path);
  }

  function onEvent(event: LodEvent) {
    const item = find(event.path);
    switch (event.type) {
      case 'started':
        if (item) item.state = 'running';
        if (!cancelling) status = t.current(event.index + 1, event.total, item?.name ?? event.path);
        break;
      case 'progress':
        overall = event.overall;
        break;
      case 'done':
        if (item) Object.assign(item, { state: 'done', triangles: event.triangles, warnings: event.warnings });
        lastFolder ||= event.folder;
        break;
      case 'failed':
        if (item) Object.assign(item, { state: 'failed', error: event.error });
        break;
      case 'cancelled':
        if (item) item.state = 'cancelled';
        break;
    }
  }

  // The listener must be in place before the first run can start.
  let listening: Promise<unknown>;
  $effect(() => {
    const stop = listen<LodEvent>('lod', (e) => onEvent(e.payload));
    listening = stop;
    return () => void stop.then((un) => un());
  });

  invoke<AppInfo>('app_info').then((v) => {
    t = stringsFor(v.lang);
    info = v;
    ratio = v.ratio;
    iterations = v.iterations;
    customDir = v.output_dir;
    place = customDir ? 'custom' : 'source';
    addEntries(v.files);
    status = t.ready;
  });

  const clamp = (value: number | null, low: number, high: number, fallback: number) =>
    value === null || !Number.isFinite(value) ? fallback : Math.min(high, Math.max(low, value));

  function tidy() {
    ratio = Math.round(clamp(ratio, 0.05, 0.95, 0.5) * 100) / 100;
    iterations = Math.round(clamp(iterations, 1, 10, 6));
  }

  async function generate() {
    if (running || !items.length) return;
    tidy();
    running = true;
    cancelling = false;
    overall = 0;
    lastFolder = '';
    status = t.processing;
    const batch = items.map((i) => i.path);
    for (const item of items) Object.assign(item, { state: 'waiting', triangles: undefined, warnings: undefined, error: undefined });
    try {
      await listening;
      const summary = await invoke<Summary>('generate', {
        files: batch,
        ratio,
        iterations,
        outputDir: place === 'custom' && customDir ? customDir : null,
      });
      if (summary.cancelled) status = t.cancelledRun(summary.done, summary.total);
      else {
        overall = 1;
        status = summary.failed ? t.completedWithIssues(summary.done, summary.total) : t.completed(summary.done, summary.total);
      }
    } catch (e) {
      status = `${t.failedRun}: ${e}`;
    } finally {
      for (const item of items) {
        if (item.state === 'waiting' || item.state === 'running') item.state = batch.includes(item.path) ? 'skipped' : 'ready';
      }
      running = false;
      cancelling = false;
    }
  }

  function cancel() {
    cancelling = true;
    status = t.cancelling;
    invoke('cancel');
  }

  function parentOf(path: string) {
    const parent = path.replace(/[\\/][^\\/]*$/, '');
    return parent.endsWith(':') ? `${parent}\\` : parent;
  }

  async function reveal() {
    const path = lastFolder || (place === 'custom' && customDir) || (items[0] ? parentOf(items[0].path) : '');
    if (!path) {
      status = t.noFolder;
      return;
    }
    try {
      await invoke('reveal_folder', { path });
    } catch (e) {
      status = String(e);
    }
  }

  async function chooseFolder() {
    const picked = await openDialog({ directory: true, title: t.outputFolder, defaultPath: customDir || undefined });
    if (typeof picked === 'string' && picked) {
      customDir = picked;
      place = 'custom';
      lastFolder = '';
    }
  }

  function setPlace(key: string) {
    place = key === 'custom' ? 'custom' : 'source';
    lastFolder = '';
  }
</script>

<AppFrame title={t.title} {status} manual={info?.manual ?? ''}>
  <Section title={t.models} grow>
    <div class="models">
      <FileList items={rows} bind:selected disabled={running} label={t.models} emptyText={t.dropHint}
        addLabel={t.addFiles} removeLabel={t.removeFiles} onadd={browse} onremove={remove} ondropfiles={addPaths} />
    </div>
    {#if hint}<div class="muted">{hint}</div>{/if}
  </Section>

  <Section title={t.settings}>
    <div class="muted">{t.settingsHint}</div>
    <div class="fields">
      <Field label={t.scale}>
        <input class="field" type="number" min="0.05" max="0.95" step="0.05" bind:value={ratio} onchange={tidy} disabled={running} />
      </Field>
      <Field label={t.iterations}>
        <input class="field" type="number" min="1" max="10" step="1" bind:value={iterations} onchange={tidy} disabled={running} />
      </Field>
    </div>
  </Section>

  <div class="progress">
    <div class="bar"><ProgressBar value={overall} label={t.progress} /></div>
    <Button label={t.cancel} disabled={!running || cancelling} onclick={cancel} />
  </div>

  {#snippet actions()}
    <OutputButton places={[{ key: 'source', label: t.nextToSource }]} {place} {customDir}
      chooseLabel={t.chooseFolder} revealLabel={t.openFolder} onplace={setPlace} onchoose={chooseFolder} onreveal={reveal} />
    <Button role="primary" label={running ? t.processing : t.generate} disabled={running || !items.length} onclick={generate} />
  {/snippet}
</AppFrame>

<style>
  .models {
    flex: 1;
    min-height: 110px;
    display: flex;
  }
  .fields {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--row-gap);
  }
  input:disabled {
    opacity: 0.45;
  }
  .progress {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
  }
  .bar {
    flex: 1;
  }
</style>
