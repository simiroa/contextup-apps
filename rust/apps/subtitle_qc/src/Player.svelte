<script lang="ts">
  // The recording (or its ffmpeg preview) with the subtitle of the current moment on it.
  import { convertFileSrc, invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { Button, ProgressBar } from '@contextup/web-shell';
  import Glyph from './Glyph.svelte';
  import type { Strings } from './strings';
  import { clock, isFailure, type View } from './types';

  let {
    view,
    t,
    errorText,
    position = $bindable(0),
  }: { view: View | null; t: Strings; errorText: (e: unknown) => string; position?: number } = $props();

  let media = $state<HTMLVideoElement | null>(null);
  let source = $state('');
  let loadedFor = '';
  let previewOf = $state(0);
  let making = $state(false);
  let failed = $state('');
  let triedPreview = false;
  let paused = $state(true);
  let duration = $state(0);
  let rate = $state(1);
  let overlay = $state(true);
  let picture = $state(false);

  const path = $derived(view?.path ?? '');
  const caption = $derived.by(() => {
    if (!view || !overlay) return '';
    // The end belongs to the next line (their times touch), and a seek can land a hair early.
    const at = position - view.offset_ms / 1000;
    return view.segments.find((s) => s.start <= at + 0.001 && at < s.end - 0.001)?.text ?? '';
  });

  async function load(forcePreview: boolean) {
    const wanted = path;
    failed = '';
    making = forcePreview || (view ? !view.direct : false);
    previewOf = 0;
    try {
      const found = await invoke<{ path: string; preview: boolean }>('media_source', { path: wanted, forcePreview });
      if (wanted !== path) return;
      triedPreview = found.preview;
      source = convertFileSrc(found.path);
    } catch (e) {
      if (wanted !== path || (isFailure(e) && e.code === 'cancelled')) return;
      failed = errorText(e);
    } finally {
      if (wanted === path) making = false;
    }
  }

  $effect(() => {
    if (path === loadedFor) return;
    loadedFor = path;
    media?.pause();
    source = '';
    position = 0;
    duration = 0;
    picture = false;
    failed = '';
    making = false;
    triedPreview = false;
    invoke('cancel_preview');
    if (path) load(false);
  });

  $effect(() => {
    const stop = listen<{ path: string; fraction: number }>('preview', (e) => {
      if (e.payload.path === path) previewOf = e.payload.fraction;
    });
    return () => void stop.then((un) => un());
  });

  $effect(() => {
    if (media) media.playbackRate = rate;
  });

  /** A container or codec the web view refuses: make a preview once. */
  function onError() {
    if (!source) return;
    if (!triedPreview) {
      triedPreview = true;
      source = '';
      load(true);
    } else {
      failed = t.previewFailed;
    }
  }

  function onMetadata() {
    if (!media) return;
    duration = Number.isFinite(media.duration) ? media.duration : 0;
    picture = media.videoWidth > 0;
    media.playbackRate = rate;
    // Chromium plays some files' sound while it cannot decode their picture.
    if (view && !view.audio && !picture && !triedPreview) onError();
  }

  export function seek(seconds: number) {
    if (!media || !source) return;
    media.currentTime = Math.max(0, Math.min(seconds, duration || seconds));
    position = media.currentTime;
  }

  export function toggle() {
    if (!media || !source) return;
    if (media.paused) media.play().catch(() => {});
    else media.pause();
  }
</script>

<div class="player">
  <div class="screen" class:audio={!picture && !making && !failed && Boolean(source)}>
    {#if source}
      <!-- The subtitles are the app's own overlay, so no track element. -->
      <!-- svelte-ignore a11y_media_has_caption -->
      <video
        bind:this={media}
        src={source}
        preload="metadata"
        class:hidden={!picture}
        onloadedmetadata={onMetadata}
        ondurationchange={() => media && Number.isFinite(media.duration) && (duration = media.duration)}
        ontimeupdate={() => media && (position = media.currentTime)}
        onplay={() => (paused = false)}
        onpause={() => (paused = true)}
        onclick={toggle}
        onerror={onError}
      ></video>
    {/if}
    {#if making}
      <div class="overlay-box">
        <span class="muted">{t.makingPreview(Math.round(previewOf * 100))}</span>
        <div class="bar"><ProgressBar value={previewOf} label={t.makingPreview(Math.round(previewOf * 100))} /></div>
        <Button label={t.cancel} onclick={() => invoke('cancel_preview')} />
      </div>
    {:else if failed}
      <div class="overlay-box">
        <span class="error">{failed}</span>
        <Button label={t.retryPreview} onclick={() => load(true)} />
      </div>
    {:else if !source}
      <div class="overlay-box">
        <span class="muted">{view ? t.noMedia : t.noSelection}</span>
        {#if view && !view.direct}<Button label={t.retryPreview} onclick={() => load(true)} />{/if}
      </div>
    {/if}
    {#if caption}<div class="caption">{caption}</div>{/if}
  </div>

  <div class="controls">
    <button class="icon" title={paused ? t.play : t.pause} aria-label={paused ? t.play : t.pause} disabled={!source} onclick={toggle}>
      <Glyph name={paused ? 'play' : 'pause'} />
    </button>
    <input
      class="seek"
      type="range"
      min="0"
      max={duration || 0}
      step="0.01"
      value={position}
      disabled={!source || !duration}
      aria-label={t.position}
      oninput={(e) => seek(Number(e.currentTarget.value))}
    />
    <span class="time muted">{clock(position)} / {clock(duration)}</span>
    <select class="rate" bind:value={rate} aria-label={t.speed} title={t.speed}>
      {#each [0.75, 1, 1.25, 1.5, 2] as value (value)}
        <option {value}>{value}x</option>
      {/each}
    </select>
    <button class="icon cc" aria-pressed={overlay} title={t.overlay} aria-label={t.overlay} onclick={() => (overlay = !overlay)}>CC</button>
  </div>
</div>

<style>
  .player {
    display: flex;
    flex-direction: column;
    gap: var(--inline-gap);
  }
  .screen {
    position: relative;
    height: clamp(110px, 24vh, 320px);
    background: var(--inset-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    overflow: hidden;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .screen.audio {
    height: 72px;
  }
  video {
    width: 100%;
    height: 100%;
    object-fit: contain;
    background: #000;
  }
  video.hidden {
    display: none;
  }
  .overlay-box {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--inline-gap);
    padding: var(--group-padding);
    text-align: center;
  }
  .bar {
    width: min(320px, 80%);
  }
  .caption {
    position: absolute;
    left: 50%;
    bottom: 8px;
    transform: translateX(-50%);
    max-width: 92%;
    padding: 2px 10px;
    border-radius: var(--radius-inner);
    background: rgba(0, 0, 0, 0.72);
    color: #fff;
    font-size: var(--text-strong);
    text-align: center;
    white-space: pre-line;
    pointer-events: none;
  }
  .controls {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
  }
  .icon {
    width: var(--control-height);
    height: var(--control-height);
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
    background: var(--surface-subtle);
    cursor: pointer;
  }
  .icon:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .seek {
    flex: 1;
    min-width: 60px;
    accent-color: var(--accent);
  }
  .time {
    font-variant-numeric: tabular-nums;
    font-size: var(--text-label);
    white-space: nowrap;
  }
  .rate {
    height: var(--control-height);
    background: var(--field-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
    padding: 0 4px;
  }
  .cc {
    font-size: var(--text-caption);
    font-weight: 700;
    color: var(--text-muted);
  }
  .cc[aria-pressed='true'] {
    background: var(--selected-bg);
    color: var(--text);
  }
  .error {
    color: var(--error-fore);
    overflow-wrap: anywhere;
  }
</style>
