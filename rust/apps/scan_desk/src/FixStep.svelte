<script lang="ts">
  // Straightening before scanning: drag the corners, turn, cut a two-page spread, or look at
  // every page at once to find the ones that went wrong.
  import { invoke } from '@tauri-apps/api/core';
  import { Button, Checkbox } from '@contextup/web-shell';
  import Picture from './Picture.svelte';
  import { explain, type Strings } from './strings';
  import { splits, type Fix, type Page, type Point, type Quad } from './types';

  let { t, page, pages, say, onselect, onscan }: {
    t: Strings;
    page: Page;
    pages: Page[];
    say: (message: string) => void;
    onselect: (id: number) => void;
    onscan: () => void;
  } = $props();

  let grid = $state(false);
  /** The fix being dragged; saved when the pointer lets go. */
  let draft = $state<Fix | null>(null);
  let failed = $state(false);
  const fix = $derived(draft ?? page.fix);
  const two = $derived(fix.split === 'auto' ? page.seen.two : fix.split === 'two');
  const sourceVersion = $derived(`${page.id} ${page.fix.quarterTurns}`);
  const resultVersion = $derived(`${page.id} ${page.revision}`);

  $effect(() => {
    void resultVersion;
    draft = null;
    failed = false;
  });

  const send = (command: string, args: Record<string, unknown>) => invoke(command, args).catch((e) => say(explain(t, e)));
  const save = (change: Partial<Fix>) => send('set_fix', { id: page.id, fix: { ...$state.snapshot(fix), ...change } });

  function within(event: PointerEvent, box: Element): Point {
    const r = box.getBoundingClientRect();
    const clamp = (v: number) => Math.min(1, Math.max(0, v));
    return [clamp((event.clientX - r.left) / r.width), clamp((event.clientY - r.top) / r.height)];
  }

  /** Follow the pointer until it lets go, then save. */
  function drag(event: PointerEvent, change: (fix: Fix, at: Point) => void) {
    const handle = event.currentTarget as HTMLElement;
    const box = handle.parentElement!;
    handle.setPointerCapture(event.pointerId);
    const next = structuredClone($state.snapshot(fix)) as Fix;
    const move = (e: PointerEvent) => {
      change(next, within(e, box));
      draft = structuredClone(next);
    };
    const stop = () => {
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', stop);
      handle.removeEventListener('pointercancel', stop);
      if (draft) save(draft);
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', stop);
    handle.addEventListener('pointercancel', stop);
  }

  const arrows: Record<string, Point> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };

  function nudge(event: KeyboardEvent, apply: (fix: Fix, dx: number, dy: number) => void) {
    const step = arrows[event.key];
    if (!step) return;
    event.preventDefault();
    const size = event.shiftKey ? 0.02 : 0.003;
    const next = structuredClone($state.snapshot(fix)) as Fix;
    apply(next, step[0] * size, step[1] * size);
    save(next);
  }

  const clamp = (v: number) => Math.min(1, Math.max(0, v));
  const points = (q: Quad) => q.map(([x, y]) => `${x},${y}`).join(' ');

  function applyAll() {
    const { raw, grayscale, split, rightFirst } = fix;
    send('set_many', { ids: pages.map((p) => p.id), raw, grayscale, split, rightFirst }).then(() => say(t.applied));
  }
</script>

<div class="fix">
  <div class="bar">
    <Button label={t.single} role={grid ? 'ghost' : 'secondary'} onclick={() => (grid = false)} />
    <Button label={t.grid} role={grid ? 'secondary' : 'ghost'} onclick={() => (grid = true)} />
    <span class="grow"></span>
    <Button label={t.applyAll} onclick={applyAll} />
    <Button label={t.toScan} role="primary" onclick={onscan} />
  </div>

  {#if grid}
    <div class="sheet">
      {#each pages as p (p.id)}
        <button class="cell" class:selected={p.id === page.id} class:warn={p.flags.length > 0} onclick={() => { onselect(p.id); grid = false; }}>
          <span class="shot">
            <Picture command="thumb" args={{ id: p.id }} version={`${p.id} ${p.fix.quarterTurns} ${p.prepared}`} lazy>
              <svg viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true">
                {#if !p.fix.raw}<polygon points={points(p.fix.corners)} />{/if}
                {#if splits(p) && p.fix.raw}<line x1={p.fix.splitX} x2={p.fix.splitX} y1="0" y2="1" />{/if}
              </svg>
            </Picture>
          </span>
          <span class="caption">{p.id}{splits(p) ? ' · 2' : ''}{p.flags.includes('no_corners') ? ` · ${t.noCorners}` : ''}{p.flags.includes('one_side') ? ` · ${t.oneSide}` : ''}{p.flags.includes('maybe_two') ? ` · ${t.maybeTwo}` : ''}</span>
        </button>
      {/each}
    </div>
  {:else}
    {#if page.flags.includes('one_side')}<div class="note">{t.oneSide}</div>{/if}
    <div class="columns">
      <figure>
        <figcaption>{fix.raw ? t.asIs : t.source}</figcaption>
        <div class="view">
          <Picture command="page_picture" args={{ id: page.id, corrected: false }} version={sourceVersion} onfail={(e) => say(explain(t, e))}>
            {#if !fix.raw}
              <svg viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true"><polygon points={points(fix.corners)} /></svg>
              {#each fix.corners as corner, i (i)}
                <button
                  class="handle"
                  style:left="{corner[0] * 100}%"
                  style:top="{corner[1] * 100}%"
                  aria-label={t.corner(i + 1)}
                  onpointerdown={(e) => drag(e, (f, at) => (f.corners[i] = at))}
                  onkeydown={(e) => nudge(e, (f, dx, dy) => (f.corners[i] = [clamp(f.corners[i][0] + dx), clamp(f.corners[i][1] + dy)]))}
                ></button>
              {/each}
            {/if}
          </Picture>
        </div>
      </figure>
      <figure>
        <figcaption>{failed ? t.crossed : t.result}</figcaption>
        <div class="view">
          {#if !failed}
            <Picture command="page_picture" args={{ id: page.id, corrected: true }} version={resultVersion} onfail={() => (failed = true)}>
              {#if two}
                <button
                  class="cut"
                  style:left="{fix.splitX * 100}%"
                  aria-label={t.splitLine}
                  onpointerdown={(e) => drag(e, (f, at) => (f.splitX = Math.min(0.9, Math.max(0.1, at[0]))))}
                  onkeydown={(e) => nudge(e, (f, dx) => (f.splitX = Math.min(0.9, Math.max(0.1, f.splitX + dx))))}
                ></button>
              {/if}
            </Picture>
          {/if}
        </div>
      </figure>
    </div>

    <div class="bar wrap">
      <Button label={t.corners} role={fix.raw ? 'ghost' : 'secondary'} onclick={() => save({ raw: false })} />
      <Button label={t.asIs} role={fix.raw ? 'secondary' : 'ghost'} onclick={() => save({ raw: true })} />
      <Button label={t.rotateLeft} onclick={() => send('rotate', { ids: [page.id], clockwise: false })} />
      <Button label={t.rotateRight} onclick={() => send('rotate', { ids: [page.id], clockwise: true })} />
      <Checkbox label={t.grayscale} checked={fix.grayscale} onchange={(v) => save({ grayscale: v })} />
      <label class="pick">
        {t.split}
        <select value={fix.split} onchange={(e) => save({ split: e.currentTarget.value as Fix['split'] })}>
          <option value="auto">{t.splitAuto(page.seen.two)}</option>
          <option value="one">{t.splitOne}</option>
          <option value="two">{t.splitTwo}</option>
        </select>
      </label>
      {#if two}<Checkbox label={t.rightFirst} checked={fix.rightFirst} onchange={(v) => save({ rightFirst: v })} />{/if}
      <span class="grow"></span>
      <Button label={t.removePage} role="danger" onclick={() => send('remove_pages', { ids: [page.id] })} />
    </div>
  {/if}
</div>

<style>
  .fix {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: var(--row-gap);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
  }
  .bar.wrap {
    flex-wrap: wrap;
  }
  .note {
    color: var(--warning-fore);
  }
  .grow {
    flex: 1;
  }
  .columns {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--section-gap);
  }
  figure {
    margin: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  figcaption {
    color: var(--text-muted);
  }
  .view {
    flex: 1;
    min-height: 0;
    padding: 14px;
    background: var(--inset-bg);
    border-radius: var(--radius-panel);
  }
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
    pointer-events: none;
  }
  polygon,
  line {
    fill: none;
    stroke: var(--accent-fore);
    stroke-width: 2px;
    vector-effect: non-scaling-stroke;
  }
  .handle {
    position: absolute;
    width: 22px;
    height: 22px;
    margin: -11px 0 0 -11px;
    border-radius: 50%;
    border: 3px solid var(--accent-fore);
    background: var(--app-bg);
    cursor: grab;
    touch-action: none;
  }
  .cut {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 14px;
    margin-left: -7px;
    border: 0;
    padding: 0;
    background: linear-gradient(to right, transparent 5px, var(--warning-fore) 5px 9px, transparent 9px);
    cursor: col-resize;
    touch-action: none;
  }
  .pick {
    display: inline-flex;
    align-items: center;
    gap: var(--inline-gap);
  }
  select {
    height: var(--control-height);
    padding: 0 8px;
    background: var(--field-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
  }
  .sheet {
    flex: 1;
    min-height: 0;
    overflow: auto;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    grid-auto-rows: 210px;
    gap: var(--inline-gap);
  }
  .cell {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px;
    min-height: 0;
    background: var(--inset-bg);
    border: 2px solid transparent;
    border-radius: var(--radius-panel);
    cursor: pointer;
  }
  .cell.warn {
    border-color: var(--warning);
  }
  .cell.selected {
    border-color: var(--accent-fore);
  }
  .shot {
    flex: 1;
    min-height: 0;
  }
  .caption {
    font-size: var(--text-caption);
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
