<script lang="ts">
  // Original and result side by side with one zoom and pan. The result is the SVG itself (an
  // <img>, so nothing in it can run), sized rather than transformed so it stays sharp.
  import { untrack } from 'svelte';
  import type { PreviewResult } from './types';
  import type { Strings } from './strings';

  let { result, fileKey, loading, message, t }: { result: PreviewResult | null; fileKey: string; loading: boolean; message: string; t: Strings } = $props();

  let paneWidth = $state(0);
  let paneHeight = $state(0);
  let zoom = $state(1);
  let x = $state(0);
  let y = $state(0);
  /** The user has zoomed or moved; otherwise the picture follows the pane size. */
  let moved = $state(false);
  let drag: { id: number; px: number; py: number } | null = null;
  let svgUrl = $state('');
  let sourceWidth = $state(0);

  $effect(() => {
    if (!result) {
      svgUrl = '';
      return;
    }
    const url = URL.createObjectURL(new Blob([result.svg], { type: 'image/svg+xml' }));
    svgUrl = url;
    return () => URL.revokeObjectURL(url);
  });

  function fit() {
    if (!result || !paneWidth || !paneHeight) return;
    zoom = Math.min(paneWidth / result.width, paneHeight / result.height) * 0.94;
    x = (paneWidth - result.width * zoom) / 2;
    y = (paneHeight - result.height * zoom) / 2;
    moved = false;
  }

  // Refit when another picture arrives, and on resize until the user takes over. `fit` reads
  // and writes the view, so it runs untracked.
  let shownKey = '';
  $effect(() => {
    const key = result ? `${fileKey}|${result.width}x${result.height}` : '';
    const size = paneWidth > 0 && paneHeight > 0 ? `${paneWidth}x${paneHeight}` : '';
    if (!key || !size) return;
    untrack(() => {
      if (key !== shownKey || !moved) {
        shownKey = key;
        fit();
      }
    });
  });

  function zoomAt(next: number, cx: number, cy: number) {
    next = Math.min(64, Math.max(0.01, next));
    x = cx - ((cx - x) * next) / zoom;
    y = cy - ((cy - y) * next) / zoom;
    zoom = next;
    moved = true;
  }

  function onwheel(event: WheelEvent) {
    if (!result) return;
    event.preventDefault();
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    zoomAt(zoom * Math.exp(-event.deltaY * 0.0015), event.clientX - box.left, event.clientY - box.top);
  }

  function ondown(event: PointerEvent) {
    if (!result || event.button !== 0) return;
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    drag = { id: event.pointerId, px: event.clientX, py: event.clientY };
  }

  function onmove(event: PointerEvent) {
    if (!drag || drag.id !== event.pointerId) return;
    x += event.clientX - drag.px;
    y += event.clientY - drag.py;
    drag = { id: event.pointerId, px: event.clientX, py: event.clientY };
    moved = true;
  }

  const width = $derived(result ? result.width * zoom : 0);
  const height = $derived(result ? result.height * zoom : 0);
  // Show the original's pixels as squares once each covers several screen pixels.
  const pixelated = $derived(sourceWidth > 0 && width / sourceWidth >= 3);
</script>

<div class="preview">
  <div class="bar">
    <span class="info">
      {#if result}{t.paths(result.paths)}{/if}
      {#if loading}<span class="busy">{t.rendering}</span>{/if}
    </span>
    <span class="percent">{result ? `${Math.round(zoom * 100)}%` : ''}</span>
    <button onclick={fit} disabled={!result}>{t.fit}</button>
    <button onclick={() => result && zoomAt(1, paneWidth / 2, paneHeight / 2)} disabled={!result}>{t.actual}</button>
  </div>
  <div class="panes">
    {#each ['original', 'result'] as side}
      <figure>
        <figcaption>{side === 'original' ? t.original : t.result}</figcaption>
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div class="pane" data-pane={side} title={result ? t.zoomHint : undefined} bind:clientWidth={paneWidth} bind:clientHeight={paneHeight}
          {onwheel} onpointerdown={ondown} onpointermove={onmove} onpointerup={() => (drag = null)} onpointercancel={() => (drag = null)} ondblclick={fit}>
          {#if result}
            <div class="art" style:left="{x}px" style:top="{y}px" style:width="{width}px" style:height="{height}px">
              {#if side === 'original'}
                <img src={result.original} alt={t.original} draggable="false" class:pixelated onload={(e) => (sourceWidth = (e.currentTarget as HTMLImageElement).naturalWidth)} />
              {:else if svgUrl}
                <img src={svgUrl} alt={t.result} draggable="false" />
                {#each result.markers as marker}
                  <!-- Only recognised parts are labelled; many layers would cover each other. -->
                  <span class="marker" class:unknown={!marker.label} title={marker.name} style:left="{marker.x * zoom}px" style:top="{marker.y * zoom}px">
                    <i></i>{#if marker.label}<b>{marker.label}</b>{/if}
                  </span>
                {/each}
              {/if}
            </div>
          {/if}
          {#if message}<div class="message">{message}</div>{/if}
        </div>
      </figure>
    {/each}
  </div>
</div>

<style>
  .preview {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
    min-height: 26px;
  }
  .info {
    flex: 1;
    min-width: 0;
    color: var(--text-muted);
    font-size: var(--text-label);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .busy {
    margin-left: 8px;
    color: var(--accent-fore);
  }
  .percent {
    color: var(--text-muted);
    font-size: var(--text-label);
    min-width: 42px;
    text-align: right;
  }
  .bar button {
    height: 26px;
    padding: 0 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-inner);
    background: var(--surface-subtle);
    font-size: var(--text-label);
    cursor: pointer;
  }
  .bar button:hover:not(:disabled) {
    background: var(--hover-bg);
  }
  .bar button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .panes {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--inline-gap);
  }
  figure {
    margin: 0;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    gap: 4px;
  }
  figcaption {
    font-size: var(--text-label);
    color: var(--text-secondary);
  }
  .pane {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    background: var(--inset-bg);
    cursor: grab;
    touch-action: none;
  }
  .pane:active {
    cursor: grabbing;
  }
  /* A checkerboard behind the artwork shows what is transparent. It is mid-grey, as in image
     editors, so black line art and white shapes both stay visible. */
  .art {
    position: absolute;
    background: repeating-conic-gradient(#c4c6c9 0% 25%, #acafb3 0% 50%) 0 0 / 16px 16px;
  }
  .art img {
    display: block;
    width: 100%;
    height: 100%;
    pointer-events: none;
  }
  .pixelated {
    image-rendering: pixelated;
  }
  .marker {
    position: absolute;
    pointer-events: none;
  }
  .marker i {
    position: absolute;
    left: -5px;
    top: -5px;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    border: 2px solid var(--accent-fore);
    background: rgba(0, 0, 0, 0.5);
  }
  .marker.unknown i {
    left: -3px;
    top: -3px;
    width: 6px;
    height: 6px;
    border-width: 1px;
    opacity: 0.8;
  }
  .marker b {
    position: absolute;
    left: 8px;
    top: -9px;
    white-space: nowrap;
    font-size: var(--text-caption);
    font-weight: 600;
    padding: 0 4px;
    border-radius: var(--radius-inner);
    background: rgba(0, 0, 0, 0.65);
    color: var(--accent-fore);
  }
  .message {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: var(--group-padding);
    text-align: center;
    color: var(--text-muted);
    pointer-events: none;
  }
</style>
