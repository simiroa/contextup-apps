<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { open as openDialog, save as saveDialog } from '@tauri-apps/plugin-dialog';
  import { AppFrame, Button, Modal } from '@contextup/web-shell';
  import { copyQuad, pageSize, turnQuad, turnedSize, type Quad } from './geometry';
  import SignaturePanel from './SignaturePanel.svelte';
  import Stage from './Stage.svelte';
  import { stringsFor, type Strings } from './strings';
  import ToolIcon from './ToolIcon.svelte';

  type AppInfo = { version: string; lang: string | null; manual: string; initial: string | null; ignored: number; extensions: string[] };
  type Picture = {
    id: number;
    name: string;
    path: string;
    width: number;
    height: number;
    corners: Quad;
    found: boolean;
    defaultOutput: string;
  };
  type Mode = 'edit' | 'preview';
  type Blend = 'multiply' | 'darken' | 'normal';
  type Placement = { x: number; y: number; scale: number; opacity: number; blend: Blend };
  type Signature = { id: number; name: string; width: number; height: number; bitmap: ImageBitmap };
  type Snapshot = { turns: number; corners: Quad; grayscale: boolean; placement: Placement };
  type Problem = { kind: string; detail: string };

  // Where 1.0.3 put a new signature, and where "reset position" returns it.
  const HOME = { x: 0.7, y: 0.85 };
  const FALLBACK: Quad = [[0.05, 0.05], [0.95, 0.05], [0.95, 0.95], [0.05, 0.95]];

  let t = $state<Strings>(stringsFor(null));
  let app = $state<AppInfo | null>(null);
  let picture = $state.raw<Picture | null>(null);
  let bitmap = $state.raw<ImageBitmap | null>(null);
  let page = $state.raw<ImageBitmap | null>(null);
  let signature = $state.raw<Signature | null>(null);

  let turns = $state(0);
  let corners = $state.raw<Quad>(FALLBACK);
  /** Grey and the signature settings stay when another picture is opened, as in 1.0.3. */
  let grayscale = $state(false);
  let placement = $state.raw<Placement>({ ...HOME, scale: 0.2, opacity: 100, blend: 'multiply' });
  let mode = $state<Mode>('edit');
  let panel = $state(false);
  let past = $state.raw<Snapshot[]>([]);
  let future = $state.raw<Snapshot[]>([]);
  /** The state when a drag or a slider move began. */
  let started: Snapshot | null = null;

  let busy = $state(false);
  let exporting = $state(false);
  let flash = $state('');
  let savedPath = $state('');
  let zoom = $state(100);
  let stage = $state<ReturnType<typeof Stage> | null>(null);

  const turned = $derived(picture ? turnedSize(picture.width, picture.height, turns) : null);
  const pageDims = $derived(turned ? pageSize(corners, turned.width, turned.height) : null);
  const crossed = $derived(!!picture && !pageDims);
  const untouched = $derived.by(() => {
    if (!picture) return false;
    // Turning there and back leaves rounding, so compare with a tolerance.
    const start = detectedFor(turns);
    return corners.every((c, i) => Math.abs(c[0] - start[i][0]) < 1e-9 && Math.abs(c[1] - start[i][1]) < 1e-9);
  });

  const status = $derived.by(() => {
    if (flash) return flash;
    if (!picture || !turned) return '';
    const parts = [t.info(picture.name, turned.width, turned.height)];
    if (crossed) parts.push(isMirroredOrCrossed() ? t.crossed : t.small);
    else if (!picture.found && untouched) parts.push(t.notFound);
    return parts.join('  ·  ');
  });

  /** Tell crossed corners apart from a page that is only too thin. */
  function isMirroredOrCrossed() {
    // Large dimensions leave only the order of the corners to fail.
    return !pageSize(corners, 20000, 20000);
  }

  /** The detected corners on the picture turned `count` times. */
  function detectedFor(count: number): Quad {
    let quad = copyQuad(picture?.corners ?? FALLBACK);
    for (let i = 0; i < count; i++) quad = turnQuad(quad, true);
    return quad;
  }

  let flashTimer = 0;
  function say(text: string, ms = 4000) {
    clearTimeout(flashTimer);
    flash = text;
    flashTimer = window.setTimeout(() => (flash = ''), ms);
  }

  /** The next edit takes a message down, so it never hides a warning about that edit. */
  function hush() {
    clearTimeout(flashTimer);
    flash = '';
  }

  function problemText(e: unknown) {
    const p = e as Problem;
    switch (p?.kind) {
      case 'unreadable':
        return t.unreadable(p.detail);
      case 'signature':
        return t.signatureFailed(p.detail);
      case 'write':
        return t.writeFailed(p.detail);
      case 'crossed':
        return t.crossed;
      case 'small':
        return t.small;
      case 'stale':
        return t.stale;
      default:
        return String(p?.detail || e);
    }
  }

  const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;

  function parentOf(path: string) {
    const parent = path.replace(/[\\/][^\\/]*$/, '');
    return parent.endsWith(':') ? `${parent}\\` : parent;
  }

  // ---------------------------------------------------------------- opening

  let opening = 0;

  async function openPath(path: string, note = '') {
    const mine = ++opening;
    busy = true;
    flash = '';
    try {
      const opened = await invoke<Picture>('open_image', { path });
      const bytes = await invoke<ArrayBuffer>('picture_pixels', { id: opened.id });
      const image = await createImageBitmap(new Blob([bytes], { type: 'image/jpeg' }));
      if (mine !== opening) {
        image.close();
        return;
      }
      bitmap?.close();
      bitmap = image;
      picture = opened;
      turns = 0;
      corners = copyQuad(opened.corners);
      // Undo never reaches back into another picture.
      past = [];
      future = [];
      started = null;
      dropPage();
      mode = 'edit';
      stage?.resetViews();
      if (note) say(note, 6000);
    } catch (e) {
      if (mine === opening && (e as Problem)?.kind !== 'stale') say(problemText(e), 8000);
    } finally {
      if (mine === opening) busy = false;
    }
  }

  async function browse() {
    const picked = await openDialog({ title: t.openTitle, filters: [{ name: t.imageFiles, extensions: app?.extensions ?? [] }] });
    if (typeof picked === 'string' && picked) await openPath(picked);
  }

  function dropped(paths: string[]) {
    const known = app?.extensions ?? [];
    const first = paths.find((p) => known.includes(p.split('.').pop()?.toLowerCase() ?? ''));
    if (!first) say(t.unsupported);
    else openPath(first, paths.length > 1 ? t.onlyFirst(paths.length) : '');
  }

  $effect(() => {
    let stop = () => {};
    let gone = false;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === 'drop' && event.payload.paths.length) dropped(event.payload.paths);
      })
      .then((un) => (gone ? un() : (stop = un)));
    return () => {
      gone = true;
      stop();
    };
  });

  invoke<AppInfo>('app_info').then((v) => {
    t = stringsFor(v.lang);
    app = v;
    if (v.initial) openPath(v.initial, v.ignored ? t.onlyFirst(v.ignored + 1) : '');
  });

  // ---------------------------------------------------------------- the preview

  /** What the preview page was (or is being) made from. */
  let pageKey = '';

  function dropPage() {
    pageKey = '';
    page?.close();
    page = null;
  }

  $effect(() => {
    if (mode !== 'preview' || !picture) return;
    const edit = { quarterTurns: turns, corners, grayscale };
    const key = JSON.stringify([picture.id, edit]);
    if (key === pageKey) return;
    const id = picture.id;
    queueMicrotask(() => renderPage(id, edit, key));
  });

  async function renderPage(id: number, edit: object, key: string) {
    if (key === pageKey) return;
    dropPage();
    pageKey = key;
    if (!pageDims) return;
    try {
      const bytes = await invoke<ArrayBuffer>('page_pixels', { id, edit });
      const image = await createImageBitmap(new Blob([bytes], { type: 'image/jpeg' }));
      if (key !== pageKey) image.close();
      else page = image;
    } catch (e) {
      if (key === pageKey && (e as Problem)?.kind !== 'stale') say(problemText(e));
    }
  }

  // ---------------------------------------------------------------- editing and history

  const snapshot = (): Snapshot => ({ turns, corners: copyQuad(corners), grayscale, placement: { ...placement } });

  function restore(s: Snapshot) {
    turns = s.turns;
    corners = copyQuad(s.corners);
    grayscale = s.grayscale;
    placement = { ...s.placement };
  }

  function remember(before: Snapshot) {
    if (JSON.stringify(before) === JSON.stringify(snapshot())) return;
    hush();
    past = [...past.slice(-199), before];
    future = [];
  }

  function record(change: () => void) {
    const before = snapshot();
    change();
    remember(before);
  }

  function begin() {
    hush();
    started ??= snapshot();
  }

  function end() {
    if (started) remember(started);
    started = null;
  }

  function undo() {
    const previous = past.at(-1);
    if (!previous || started) return;
    hush();
    future = [...future, snapshot()];
    past = past.slice(0, -1);
    restore(previous);
  }

  function redo() {
    const next = future.at(-1);
    if (!next || started) return;
    hush();
    past = [...past, snapshot()];
    future = future.slice(0, -1);
    restore(next);
  }

  function rotate(clockwise: boolean) {
    if (!picture) return;
    record(() => {
      turns = (turns + (clockwise ? 1 : 3)) % 4;
      // The corners turn with the picture, so adjustments survive.
      corners = turnQuad(corners, clockwise);
    });
  }

  function reset() {
    if (picture) record(() => (corners = detectedFor(turns)));
  }

  function toggleGray() {
    if (picture) record(() => (grayscale = !grayscale));
  }

  function setMode(next: Mode) {
    if (!picture || (next === 'preview' && !pageDims)) return;
    mode = next;
  }

  // ---------------------------------------------------------------- signature

  async function pickSignature() {
    const picked = await openDialog({ title: t.loadSignatureTitle, filters: [{ name: t.pngImage, extensions: ['png'] }] });
    if (typeof picked !== 'string' || !picked) return;
    try {
      const loaded = await invoke<Omit<Signature, 'bitmap'>>('load_signature', { path: picked });
      const bytes = await invoke<ArrayBuffer>('signature_pixels', { id: loaded.id });
      const image = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
      signature?.bitmap.close();
      signature = { ...loaded, bitmap: image };
      panel = true;
      setMode('preview');
    } catch (e) {
      say(problemText(e), 8000);
    }
  }

  async function removeSignature() {
    if (!signature) return;
    const { id, bitmap: image } = signature;
    // The screen first: an export right after must not ask for a signature that is going away.
    signature = null;
    image.close();
    await invoke('remove_signature', { id });
  }

  // ---------------------------------------------------------------- export

  async function exportPng() {
    // Not while another picture is on its way in: the one on screen is about to be replaced.
    if (!picture || !pageDims || exporting || busy) return;
    const source = picture;
    const edit = { quarterTurns: turns, corners: copyQuad(corners), grayscale };
    const signing = signature ? { id: signature.id, ...placement } : null;
    const path = await saveDialog({ title: t.exportTitle, defaultPath: source.defaultOutput, filters: [{ name: t.pngImage, extensions: ['png'] }] });
    if (!path) return;
    exporting = true;
    try {
      const done = await invoke<{ path: string }>('export_png', { id: source.id, edit, signing, path });
      savedPath = done.path;
      say(t.saved(baseName(done.path)), 2500);
    } catch (e) {
      // Every failed save is said out loud.
      say(problemText(e), 10000);
    } finally {
      exporting = false;
    }
  }

  async function openFolder() {
    const folder = parentOf(savedPath);
    savedPath = '';
    try {
      await invoke('reveal_folder', { path: folder });
    } catch (e) {
      say(String(e));
    }
  }

  // ---------------------------------------------------------------- keys

  /** Matched by physical key, so they work with a Korean input method on too. */
  function onkey(e: KeyboardEvent) {
    if (savedPath) return;
    if (e.ctrlKey || e.metaKey) {
      const action = { KeyZ: e.shiftKey ? redo : undo, KeyY: redo, KeyO: browse, KeyS: exportPng }[e.code];
      if (action && !e.altKey) {
        e.preventDefault();
        action();
      }
      return;
    }
    if (e.altKey || (e.target as HTMLElement | null)?.tagName === 'SELECT') return;
    const action = {
      KeyE: () => setMode('edit'),
      KeyP: () => setMode('preview'),
      KeyR: () => rotate(!e.shiftKey),
      KeyG: toggleGray,
      KeyS: () => picture && (panel = !panel),
      Digit0: () => stage?.fit(),
      Numpad0: () => stage?.fit(),
      Equal: () => picture && stage?.zoomBy(1.2),
      NumpadAdd: () => picture && stage?.zoomBy(1.2),
      Minus: () => picture && stage?.zoomBy(1 / 1.2),
      NumpadSubtract: () => picture && stage?.zoomBy(1 / 1.2),
    }[e.code];
    if (action) {
      e.preventDefault();
      action();
    }
  }
</script>

<svelte:window onkeydown={onkey} />

<AppFrame title={t.title} {status} manual={app?.manual ?? ''}>
  <div class="toolbar">
    <div class="row">
      <div class="group side">
        <!-- The text goes in as a child: Button puts its `label` before child content. -->
        <Button title="Ctrl+O" onclick={browse}><ToolIcon name="folder-open" />{t.open}</Button>
        <span class="vline"></span>
        <button class="tool square" title="{t.undo} (Ctrl+Z)" aria-label={t.undo} disabled={!past.length} onclick={undo}><ToolIcon name="undo" /></button>
        <button class="tool square" title="{t.redo} (Ctrl+Y)" aria-label={t.redo} disabled={!future.length} onclick={redo}><ToolIcon name="redo" /></button>
      </div>
      <div class="segment" role="group">
        <button aria-pressed={mode === 'edit'} title={t.editTip} disabled={!picture} onclick={() => setMode('edit')}>{t.edit}</button>
        <button aria-pressed={mode === 'preview'} title={t.previewTip} disabled={!pageDims} onclick={() => setMode('preview')}>{t.preview}</button>
      </div>
      <div class="group side end">
        <button class="tool" aria-pressed={panel && !!picture} title={t.signatureTip} disabled={!picture} onclick={() => (panel = !panel)}>
          <ToolIcon name="pen" />{t.signature}
        </button>
      </div>
    </div>
    <div class="row">
      <div class="group">
        {#if mode === 'edit'}
          <button class="tool" title={t.resetTip} disabled={!picture} onclick={reset}><ToolIcon name="refresh" />{t.reset}</button>
        {/if}
        <button class="tool square" title={t.rotateCcw} aria-label={t.rotateCcw} disabled={!picture} onclick={() => rotate(false)}><ToolIcon name="rotate-ccw" /></button>
        <button class="tool square" title={t.rotateCw} aria-label={t.rotateCw} disabled={!picture} onclick={() => rotate(true)}><ToolIcon name="rotate-cw" /></button>
        <button class="tool" aria-pressed={grayscale} title={t.grayscaleTip} disabled={!picture} onclick={toggleGray}><ToolIcon name="contrast" />{t.grayscale}</button>
      </div>
      <span class="spacer"></span>
      <div class="group">
        <button class="tool" title={t.fitTip} disabled={!picture} onclick={() => stage?.fit()}><ToolIcon name="maximize" />{t.fit}</button>
        <button class="tool square" title={t.zoomOut} aria-label={t.zoomOut} disabled={!picture} onclick={() => stage?.zoomBy(1 / 1.2)}><ToolIcon name="minus" /></button>
        <span class="zoom">{zoom}%</span>
        <button class="tool square" title={t.zoomIn} aria-label={t.zoomIn} disabled={!picture} onclick={() => stage?.zoomBy(1.2)}><ToolIcon name="plus" /></button>
      </div>
    </div>
  </div>

  <div class="content">
    <Stage
      bind:this={stage}
      {mode}
      picture={bitmap}
      {turns}
      {corners}
      valid={!!pageDims}
      {page}
      pageSize={pageDims}
      {signature}
      {placement}
      label={t.canvas}
      emptyText={t.openHint}
      emptyHint={t.openHintSub}
      busyText={t.opening}
      {busy}
      onopen={browse}
      onbegin={begin}
      oncorners={(next) => (corners = next)}
      onplacement={(patch) => (placement = { ...placement, ...patch })}
      onend={end}
      onzoom={(percent) => (zoom = percent)}
    />
    {#if panel && picture}
      <SignaturePanel
        {t}
        name={signature?.name ?? ''}
        blend={placement.blend}
        opacity={placement.opacity}
        onload={pickSignature}
        onremove={removeSignature}
        onblend={(blend) => record(() => (placement = { ...placement, blend }))}
        onopacity={(opacity) => {
          begin();
          placement = { ...placement, opacity };
        }}
        onopacitydone={end}
        onreset={() => record(() => (placement = { ...placement, ...HOME }))}
      />
    {/if}
  </div>

  {#snippet actions()}
    <Button role="primary" label={exporting ? t.exporting : t.export} title="Ctrl+S" disabled={!pageDims || exporting || busy} onclick={exportPng} />
  {/snippet}
</AppFrame>

{#if savedPath}
  <Modal title={t.savedTitle} closeLabel={t.close} width={480} onclose={() => (savedPath = '')}>
    <div class="saved">{savedPath}</div>
    {#snippet actions()}
      <Button label={t.close} onclick={() => (savedPath = '')} />
      <Button role="primary" label={t.openFolder} onclick={openFolder} />
    {/snippet}
  </Modal>
{/if}

<style>
  .toolbar {
    display: flex;
    flex-direction: column;
    gap: var(--inline-gap);
    flex: none;
  }
  .row,
  .group {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
  }
  /* Equal sides keep the Edit/Preview switch in the middle. */
  .side {
    flex: 1;
    min-width: 0;
  }
  .end {
    justify-content: flex-end;
  }
  .spacer {
    flex: 1;
  }
  .vline {
    width: 1px;
    height: 20px;
    background: var(--border);
  }
  .tool {
    height: var(--control-height);
    padding: 0 12px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    flex: none;
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
    background: var(--surface-subtle);
    white-space: nowrap;
    cursor: pointer;
  }
  .square {
    width: var(--control-height);
    padding: 0;
  }
  .tool:hover:not(:disabled) {
    background: var(--hover-bg);
  }
  .tool[aria-pressed='true'] {
    background: var(--accent-soft);
    border-color: var(--accent);
  }
  .tool:disabled,
  .segment button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .segment {
    display: flex;
    flex: none;
    padding: 2px;
    gap: 2px;
    background: var(--inset-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
  }
  .segment button {
    height: calc(var(--control-height) - 6px);
    min-width: 76px;
    padding: 0 12px;
    border: 0;
    border-radius: var(--radius-inner);
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }
  .segment button[aria-pressed='true'] {
    background: var(--accent);
    color: var(--on-accent);
  }
  .zoom {
    width: 48px;
    text-align: center;
    color: var(--text-secondary);
    font-variant-numeric: tabular-nums;
  }
  .content {
    flex: 1;
    min-height: 0;
    display: flex;
    gap: var(--section-gap);
  }
  .saved {
    user-select: text;
    overflow-wrap: anywhere;
    color: var(--text-secondary);
  }
</style>
