<script lang="ts">
  // The scanner bed and the output tray: the page being read with the light passing over it,
  // and the text of the page that came out last.
  import { invoke } from '@tauri-apps/api/core';
  import Picture from './Picture.svelte';
  import type { Strings } from './strings';
  import type { Page } from './types';

  let { t, page, pages }: { t: Strings; page: Page; pages: Page[] } = $props();

  const reading = $derived(pages.find((p) => p.status === 'reading'));
  const onBed = $derived(reading ?? page);
  const out = $derived(page.status === 'done' && !reading ? page : [...pages].reverse().find((p) => p.status === 'done'));
  const outKey = $derived(out ? `${out.id} ${out.seconds} ${out.revision}` : '');

  let text = $state('');
  $effect(() => {
    if (!outKey) {
      text = '';
      return;
    }
    const id = Number(outKey.split(' ')[0]);
    invoke<{ text: string }>('page_text', { id, part: 0 })
      .then((r) => (text = r.text))
      .catch(() => (text = ''));
  });
</script>

<div class="bed">
  <div class="glass">
    <Picture command="page_picture" args={{ id: onBed.id, corrected: true }} version={`${onBed.id} ${onBed.revision}`}>
      {#if reading}<span class="beam" aria-hidden="true"></span>{/if}
    </Picture>
  </div>
  <div class="muted" aria-live="polite">{reading ? t.scanning(reading.id) : t.idle}</div>
</div>
<aside>
  <div class="head muted"><span>{t.output}</span><span>{out?.parts[0]?.file ?? ''}</span></div>
  <pre>{text || t.noOutput}</pre>
</aside>

<style>
  .bed {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--row-gap);
  }
  .glass {
    flex: 1;
    min-height: 0;
    align-self: stretch;
    padding: 20px;
    background: var(--inset-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
  }
  .beam {
    position: absolute;
    left: 0;
    right: 0;
    height: 3px;
    background: var(--accent-fore);
    box-shadow: 0 0 22px 10px color-mix(in srgb, var(--accent-fore) 35%, transparent);
    animation: sweep 2.4s linear infinite alternate;
  }
  @keyframes sweep {
    from {
      top: 1%;
    }
    to {
      top: 98%;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .beam {
      animation: none;
      top: 50%;
    }
  }
  aside {
    width: 34%;
    min-width: 260px;
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  .head {
    display: flex;
    justify-content: space-between;
  }
  pre {
    flex: 1;
    min-height: 0;
    margin: 0;
    overflow: auto;
    padding: var(--group-padding);
    background: var(--surface-bg);
    border-radius: var(--radius-panel);
    font-family: var(--font-mono);
    font-size: var(--text-label);
    line-height: 1.7;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }
</style>
