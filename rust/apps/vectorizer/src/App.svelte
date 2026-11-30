<script lang="ts">
  import { untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { open as openDialog } from '@tauri-apps/plugin-dialog';
  import { AppFrame, Button, Checkbox, FileList, OutputButton, ProgressBar, Section, Select, Well } from '@contextup/web-shell';
  import LayerTree from './LayerTree.svelte';
  import Preview from './Preview.svelte';
  import { stringsFor, type Strings } from './strings';
  import type { AppError, AppInfo, FileEntry, JobEvent, Opened, Options, Preset, PreviewResult, Settings, Summary, TraceSettings, Tree, TreeNode, Warning } from './types';

  type Item = FileEntry & {
    state: 'ready' | 'waiting' | 'running' | 'done' | 'failed' | 'cancelled' | 'skipped';
    folder?: string;
    layers?: number;
    warnings?: Warning[];
    error?: AppError;
  };

  const PRESETS: Preset[] = ['logo', 'photo', 'lineart', 'pixel'];
  const CURVES = ['spline', 'polygon', 'pixel'] as const;

  let t = $state<Strings>(stringsFor(null));
  let info = $state<AppInfo | null>(null);
  let items = $state<Item[]>([]);
  let selected = $state<string[]>([]);
  let opened = $state<Record<string, Opened>>({});
  let options = $state<Options | null>(null);
  let customDir = $state('');
  let place = $state<'source' | 'custom'>('source');

  let result = $state<PreviewResult | null>(null);
  let previewKey = $state('');
  let previewError = $state<AppError | null>(null);
  let previewing = $state(false);
  let generation = 0;

  let running = $state(false);
  let cancelling = $state(false);
  let overall = $state(0);
  let status = $state('');
  /** The first folder the last run wrote. */
  let lastFolder = $state('');

  /** The file whose layers and preview are shown. */
  const current = $derived.by(() => {
    const picked = selected[selected.length - 1];
    return items.find((i) => i.path === picked) ?? items[0] ?? null;
  });
  const doc = $derived(current ? opened[current.path] : undefined);
  const layered = $derived(!!doc?.tree && !doc.tree.flat);
  const hasPsd = $derived(items.some((i) => i.psd && !opened[i.path]?.tree?.flat));
  const hasPicture = $derived(items.length === 0 || items.some((i) => !i.psd));
  const noOutputs = $derived(!!options && !(options.png_layers || options.svg_layers || options.combined_svg || options.rig));
  const rows = $derived(items.map((i) => ({ key: i.path, name: i.name, title: i.path, note: note(i), tone: tone(i) })));

  const layerCounts = $derived.by(() => {
    if (!doc?.tree || doc.tree.flat) return null;
    const all = leaves(doc.tree.nodes);
    return { chosen: all.filter((id) => doc.checked.has(id)).length, total: all.length };
  });
  const focusName = $derived(doc?.focus != null && doc.tree ? (find(doc.tree.nodes, doc.focus)?.name ?? '') : '');

  const previewMessage = $derived.by(() => {
    if (!current) return t.previewEmpty;
    if (previewError) return errorText(previewError);
    if (!result) return previewing ? t.rendering : t.opening;
    if (result.no_background) return t.noBackground;
    return '';
  });

  function leaves(nodes: TreeNode[]): number[] {
    return nodes.flatMap((n) => (n.kind === 'group' ? leaves(n.children) : n.enabled ? [n.id] : []));
  }

  function find(nodes: TreeNode[], id: number): TreeNode | undefined {
    for (const node of nodes) {
      if (node.id === id) return node;
      const inside = find(node.children, id);
      if (inside) return inside;
    }
  }

  function errorText(error: AppError) {
    const text = t.errors[error.code] ?? error.code;
    return error.detail && (error.code === 'read' || error.code === 'write') ? `${text} (${error.detail})` : text;
  }

  function folderName(path: string) {
    return path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || path;
  }

  function warningText(w: Warning) {
    if (w.kind === 'effects') return t.warnEffects(w.count);
    if (w.kind === 'blend_modes') return t.warnBlend(w.count);
    if (w.kind === 'skipped') return t.warnSkipped(w.count);
    return t.warnNoBackground;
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
        return item.error ? errorText(item.error) : t.failedRun;
      case 'done':
        return [t.saved(item.layers ?? 0, folderName(item.folder ?? '')), ...(item.warnings ?? []).map(warningText)].join(' · ');
      default: {
        const error = opened[item.path]?.error;
        return error ? errorText(error) : '';
      }
    }
  }

  function tone(item: Item) {
    if (item.state === 'failed' || (item.state === 'ready' && opened[item.path]?.error)) return 'error' as const;
    if (item.state === 'running') return 'accent' as const;
    if (item.state === 'done') return item.warnings?.some((w) => w.kind === 'no_background') ? ('warning' as const) : ('success' as const);
    return 'muted' as const;
  }

  // ---------------------------------------------------------------- files

  function addEntries(entries: FileEntry[]) {
    const known = new Set(items.map((i) => i.path.toLowerCase()));
    let first = '';
    for (const entry of entries) {
      if (!known.has(entry.path.toLowerCase())) {
        known.add(entry.path.toLowerCase());
        items.push({ ...entry, state: 'ready' });
        first ||= entry.path;
      }
    }
    if (first) selected = [first];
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
    for (const key of keys) delete opened[key];
  }

  /** Read the layer tree once per file. */
  const loading = new Set<string>();
  async function load(path: string) {
    if (opened[path] || loading.has(path)) return;
    loading.add(path);
    const state: Opened = { checked: new Set(), collapsed: new Set(), focus: null };
    try {
      const tree = await invoke<Tree>('open_file', { path });
      state.tree = tree;
      state.checked = new Set(tree.selected);
      // Hidden groups start closed, as they hold nothing that is chosen.
      const collapse = (nodes: TreeNode[]) => {
        for (const node of nodes) {
          if (node.kind === 'group') {
            if (!node.visible) state.collapsed.add(node.id);
            collapse(node.children);
          }
        }
      };
      collapse(tree.nodes);
    } catch (e) {
      state.error = e as AppError;
    } finally {
      loading.delete(path);
    }
    if (items.some((i) => i.path === path)) opened[path] = state;
  }

  $effect(() => {
    const path = current?.path;
    if (path) untrack(() => load(path));
  });

  // ---------------------------------------------------------------- layers

  function check(ids: number[], on: boolean) {
    if (!current || !doc) return;
    const next = new Set(doc.checked);
    for (const id of ids) {
      if (on) next.add(id);
      else next.delete(id);
    }
    opened[current.path] = { ...doc, checked: next };
  }

  function chooseLayers(ids: number[]) {
    if (current && doc) opened[current.path] = { ...doc, checked: new Set(ids) };
  }

  function collapse(id: number) {
    if (!current || !doc) return;
    const next = new Set(doc.collapsed);
    if (!next.delete(id)) next.add(id);
    opened[current.path] = { ...doc, collapsed: next };
  }

  function focusLayer(id: number | null) {
    if (current && doc) opened[current.path] = { ...doc, focus: id };
  }

  // ---------------------------------------------------------------- preview

  // What the preview depends on; anything else (output choices, folders) does not redraw it.
  const previewRequest = $derived.by(() => {
    if (!current || !options || !doc || doc.error) return null;
    const { trace, remove_background, tolerance, rig } = options;
    const layers = doc.tree && !doc.tree.flat;
    return {
      path: current.path,
      selected: layers ? [...doc.checked].sort((a, b) => a - b) : null,
      focus: layers ? doc.focus : null,
      trace: { ...trace },
      remove_background,
      tolerance,
      rig: layers ? rig : false,
    };
  });
  const previewSignature = $derived(previewRequest ? JSON.stringify(previewRequest) : '');

  $effect(() => {
    const signature = previewSignature;
    // A file that cannot be opened never gets a request, so its error is read here.
    const failed = doc?.error ?? null;
    if (!signature) {
      untrack(() => {
        result = null;
        previewing = false;
        previewError = failed;
      });
      return;
    }
    const request = JSON.parse(signature);
    untrack(() => {
      if (previewKey !== request.path) result = null;
      previewError = null;
    });
    const timer = setTimeout(() => draw(request), 150);
    return () => clearTimeout(timer);
  });

  async function draw(request: NonNullable<typeof previewRequest>) {
    if (!options) return;
    const mine = ++generation;
    previewing = true;
    previewKey = request.path;
    try {
      const drawn = await invoke<PreviewResult>('render_preview', {
        request: {
          path: request.path,
          selected: request.selected,
          focus: request.focus,
          generation: mine,
          options: { ...$state.snapshot(options), trace: request.trace, rig: request.rig },
        },
      });
      if (mine === generation) result = drawn;
    } catch (e) {
      const error = e as AppError;
      if (mine === generation && error.code !== 'stale') {
        result = null;
        previewError = error;
      }
    } finally {
      if (mine === generation) previewing = false;
    }
  }

  // ---------------------------------------------------------------- settings

  let saveTimer: ReturnType<typeof setTimeout> | undefined;
  const saved = $derived<Settings | null>(options ? { options: $state.snapshot(options), output_dir: customDir, custom_output: place === 'custom' } : null);
  $effect(() => {
    if (!saved) return;
    const settings = saved;
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => invoke('save_settings', { settings }).catch(() => {}), 400);
  });

  function setPreset(preset: Preset) {
    const found = info?.presets.find((p) => p.preset === preset);
    if (options && found) options.trace = { ...found.settings };
  }

  type Slider = { key: 'speckle' | 'color_precision' | 'layer_difference' | 'corner_threshold' | 'threshold'; label: string; min: number; max: number };
  const sliders = $derived.by<Slider[]>(() => {
    const lineart = options?.trace.preset === 'lineart';
    const all: (Slider | false)[] = [
      lineart && { key: 'threshold', label: t.threshold, min: 1, max: 254 },
      { key: 'speckle', label: t.speckle, min: 0, max: 100 },
      !lineart && { key: 'color_precision', label: t.colorPrecision, min: 1, max: 8 },
      !lineart && { key: 'layer_difference', label: t.layerDifference, min: 0, max: 128 },
      { key: 'corner_threshold', label: t.corner, min: 0, max: 180 },
    ];
    return all.filter((s): s is Slider => !!s);
  });

  function setSlider(key: Slider['key'], value: string) {
    if (options) options.trace = { ...options.trace, [key]: Number(value) } as TraceSettings;
  }

  // ---------------------------------------------------------------- run

  function onEvent(event: JobEvent) {
    const item = items.find((i) => i.path === event.path);
    switch (event.type) {
      case 'started':
        if (item) item.state = 'running';
        if (!cancelling) status = t.current(event.index + 1, event.total, item?.name ?? event.path);
        break;
      case 'progress':
        overall = event.overall;
        if (!cancelling && event.layer) status = `${item?.name ?? ''} · ${event.layer}`;
        break;
      case 'done':
        if (item) Object.assign(item, { state: 'done', folder: event.folder, layers: event.layers, warnings: event.warnings });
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
    const stop = listen<JobEvent>('job', (e) => onEvent(e.payload));
    listening = stop;
    return () => void stop.then((un) => un());
  });

  async function convert() {
    if (running || !items.length || !options) return;
    running = true;
    cancelling = false;
    overall = 0;
    lastFolder = '';
    status = t.converting;
    const requests = items.map((i) => {
      const state = opened[i.path];
      return { path: i.path, selected: state?.tree && !state.tree.flat ? [...state.checked] : null };
    });
    for (const item of items) Object.assign(item, { state: 'waiting', folder: undefined, warnings: undefined, error: undefined });
    try {
      await listening;
      const summary = await invoke<Summary>('convert', {
        requests,
        options: $state.snapshot(options),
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
        if (item.state === 'waiting' || item.state === 'running') item.state = 'skipped';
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

  // ---------------------------------------------------------------- output

  function parentOf(path: string) {
    const parent = path.replace(/[\\/][^\\/]*$/, '');
    return parent.endsWith(':') ? `${parent}\\` : parent;
  }

  async function reveal() {
    const path = lastFolder || (place === 'custom' && customDir) || (current ? parentOf(current.path) : '');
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

  invoke<AppInfo>('app_info').then((v) => {
    t = stringsFor(v.lang);
    info = v;
    options = v.settings.options;
    customDir = v.settings.output_dir;
    place = v.settings.custom_output && v.settings.output_dir ? 'custom' : 'source';
    addEntries(v.files);
    status = t.ready;
  });
</script>

<AppFrame title={t.title} {status} manual={info?.manual ?? ''}>
  <div class="workspace">
    <aside class="left">
      <Section title={t.files}>
        <div class="files">
          <FileList items={rows} bind:selected disabled={running} label={t.files} emptyText={t.dropHint}
            addLabel={t.addFiles} removeLabel={t.removeFiles} onadd={browse} onremove={remove} ondropfiles={addPaths} />
        </div>
      </Section>
      <Section grow>
        {#snippet head()}
          <span class="head-title">{t.layers}</span>
          {#if layerCounts}<span class="count">{t.checked(layerCounts.chosen, layerCounts.total)}</span>{/if}
        {/snippet}
        {#if layered && doc?.tree}
          <div class="quick">
            <button disabled={running} onclick={() => chooseLayers(leaves(doc.tree!.nodes))}>{t.all}</button>
            <button disabled={running} onclick={() => chooseLayers([])}>{t.none}</button>
            <button disabled={running} onclick={() => chooseLayers(doc.tree!.selected)}>{t.visible}</button>
          </div>
        {/if}
        <Well grow padded={false}>
          {#if layered && doc?.tree}
            <LayerTree nodes={doc.tree.nodes} checked={doc.checked} collapsed={doc.collapsed} focus={doc.focus} disabled={running} {t}
              oncheck={check} oncollapse={collapse} onfocus={focusLayer} />
          {:else}
            <div class="empty">
              {#if current && !doc}{t.opening}{:else if doc?.error}{errorText(doc.error)}{:else if current?.psd}{t.noLayers}{:else}{t.layersHint}{/if}
            </div>
          {/if}
        </Well>
      </Section>
    </aside>

    <div class="center">
      {#if focusName}
        <div class="focus">
          <span>{t.focused(focusName)}</span>
          <button onclick={() => focusLayer(null)}>{t.showAll}</button>
        </div>
      {/if}
      <Preview {result} fileKey={previewKey} loading={previewing} message={previewMessage} {t} />
      {#if result?.reduced}<div class="muted note">{t.reduced}</div>{/if}
    </div>

    <aside class="right">
      {#if options}
        <Section title={t.vector}>
          <div class="field-row">
            <span>{t.preset}</span>
            <Select options={PRESETS.map((p) => t.presets[p])} value={t.presets[options.trace.preset]} disabled={running}
              onchange={(label) => setPreset(PRESETS.find((p) => t.presets[p] === label) ?? 'logo')} />
          </div>
          <details>
            <summary>{t.details}</summary>
            <div class="sliders">
              {#each sliders as slider (slider.key)}
                <label class="slider">
                  <span>{slider.label}</span>
                  <output>{options.trace[slider.key]}</output>
                  <input type="range" data-setting={slider.key} min={slider.min} max={slider.max} value={options.trace[slider.key]} disabled={running}
                    oninput={(e) => setSlider(slider.key, e.currentTarget.value)} />
                </label>
              {/each}
              <div class="field-row">
                <span>{t.curve}</span>
                <Select options={CURVES.map((c) => t.curves[c])} value={t.curves[options.trace.curve]} disabled={running}
                  onchange={(label) => options && (options.trace = { ...options.trace, curve: CURVES.find((c) => t.curves[c] === label) ?? 'spline' })} />
              </div>
              <Button role="ghost" label={t.reset} disabled={running} onclick={() => setPreset(options!.trace.preset)} />
            </div>
          </details>
        </Section>

        {#if hasPicture}
          <Section title={t.background}>
            <Checkbox label={t.removeBackground} bind:checked={options.remove_background} disabled={running} />
            {#if options.remove_background}
              <label class="slider">
                <span>{t.tolerance}</span>
                <output>{options.tolerance}</output>
                <input type="range" data-setting="tolerance" min="0" max="100" value={options.tolerance} disabled={running}
                  oninput={(e) => options && (options.tolerance = Number(e.currentTarget.value))} />
              </label>
            {/if}
            <div class="muted hint">{t.backgroundHint}</div>
          </Section>
        {/if}

        {#if hasPsd}
          <Section title={t.psdOutput}>
            <Checkbox label={t.pngLayers} bind:checked={options.png_layers} disabled={running} />
            <Checkbox label={t.svgLayers} bind:checked={options.svg_layers} disabled={running} />
            <Checkbox label={t.combinedSvg} bind:checked={options.combined_svg} disabled={running} />
            <div class="rig">
              <Checkbox label={t.rig} bind:checked={options.rig} disabled={running} />
              <div class="muted hint">{t.rigHint}</div>
            </div>
            {#if noOutputs}<div class="warn">{t.noOutputs}</div>{/if}
          </Section>
        {/if}
      {/if}
    </aside>
  </div>

  <div class="progress">
    <div class="bar"><ProgressBar value={overall} label={t.progress} /></div>
    <Button label={t.cancel} disabled={!running || cancelling} onclick={cancel} />
  </div>

  {#snippet actions()}
    <OutputButton places={[{ key: 'source', label: t.nextToSource }]} {place} {customDir}
      chooseLabel={t.chooseFolder} revealLabel={t.openFolder} onplace={setPlace} onchoose={chooseFolder} onreveal={reveal} />
    <Button role="primary" label={running ? t.converting : t.convert} disabled={running || !items.length} onclick={convert} />
  {/snippet}
</AppFrame>

<style>
  /* Korean wraps between words, not inside them. */
  .workspace,
  .workspace :global(.empty) {
    word-break: keep-all;
    overflow-wrap: anywhere;
  }
  .workspace {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 250px minmax(0, 1fr) 250px;
    gap: var(--section-gap);
  }
  aside,
  .center {
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  aside {
    gap: var(--section-gap);
  }
  .right {
    overflow: auto;
    padding-right: 2px;
  }
  /* The settings keep their height and the column scrolls; only the layer list may shrink. */
  .right > :global(section),
  .left > :global(section:first-child) {
    flex: none;
  }
  .center {
    gap: var(--label-gap);
  }
  .files {
    height: clamp(140px, 26vh, 240px);
    display: flex;
  }
  .head-title {
    flex: 1;
  }
  .count {
    font-weight: 400;
    font-size: var(--text-label);
    color: var(--text-muted);
  }
  .quick {
    display: flex;
    gap: 4px;
    margin-top: -4px;
  }
  .quick button,
  .focus button {
    height: 24px;
    padding: 0 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-inner);
    background: var(--surface-subtle);
    font-size: var(--text-label);
    cursor: pointer;
  }
  .quick button:hover:not(:disabled),
  .focus button:hover {
    background: var(--hover-bg);
  }
  .empty {
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: var(--group-padding);
    text-align: center;
    color: var(--text-muted);
  }
  .focus {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
    font-size: var(--text-label);
    color: var(--accent-fore);
  }
  .focus span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .note,
  .hint {
    font-size: var(--text-label);
  }
  .field-row {
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  .field-row > span,
  .slider > span {
    font-size: var(--text-label);
    color: var(--text-secondary);
  }
  summary {
    cursor: pointer;
    color: var(--text-secondary);
  }
  .sliders {
    display: flex;
    flex-direction: column;
    gap: var(--inline-gap);
    padding-top: var(--inline-gap);
  }
  .slider {
    display: grid;
    grid-template-columns: 1fr auto;
    align-items: center;
    row-gap: 2px;
  }
  .slider output {
    font-size: var(--text-label);
    color: var(--text-muted);
  }
  .slider input {
    grid-column: 1 / -1;
    width: 100%;
    margin: 0;
    accent-color: var(--accent);
  }
  .rig {
    border-top: 1px solid var(--divider);
    padding-top: var(--inline-gap);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .warn {
    color: var(--warning-fore);
    font-size: var(--text-label);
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
