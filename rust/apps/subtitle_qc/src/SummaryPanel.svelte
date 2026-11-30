<script lang="ts">
  // The Ollama summary of the selected recording.
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { Button, Section } from '@contextup/web-shell';
  import Glyph from './Glyph.svelte';
  import type { Strings } from './strings';
  import { isFailure, type View } from './types';

  let {
    view,
    t,
    errorText,
    model = $bindable(''),
    busy = $bindable(false),
    onmodel,
    onview,
    onstatus,
    onsave,
  }: {
    view: View | null;
    t: Strings;
    errorText: (e: unknown) => string;
    model?: string;
    busy?: boolean;
    onmodel: (model: string) => void;
    onview: (view: View) => void;
    onstatus: (text: string) => void;
    onsave: () => void;
  } = $props();

  let models = $state<string[]>([]);
  let problem = $state('');
  let partial = $state('');
  let busyPath = $state('');
  let draft = $state('');
  let shownFor = '';

  const mine = $derived(busy && view?.path === busyPath);
  const shown = $derived(mine ? partial : draft);

  // Take the stored summary when another recording or a new summary arrives.
  $effect(() => {
    const key = `${view?.path ?? ''}\n${view?.summary ?? ''}`;
    if (key !== shownFor) {
      shownFor = key;
      draft = view?.summary ?? '';
    }
  });

  // The list and the saved choice arrive in either order: always have a listed model chosen.
  // Without a saved one, the first that is not made for translating.
  $effect(() => {
    if (models.length && !models.includes(model)) model = models.find((name) => !/translat/i.test(name)) ?? models[0];
  });

  export async function refresh() {
    try {
      models = await invoke<string[]>('ollama_models');
      problem = '';
    } catch (e) {
      models = [];
      problem = errorText(e);
    }
  }

  $effect(() => {
    const stop = listen<{ path: string; text: string }>('summary', (e) => {
      if (e.payload.path === busyPath) partial = e.payload.text;
    });
    return () => void stop.then((un) => un());
  });

  refresh();

  async function summarize() {
    if (!view || busy || !model) return;
    const path = view.path;
    busy = true;
    busyPath = path;
    partial = '';
    onstatus(t.summarizing);
    const long = view.segments.reduce((n, s) => n + s.text.length, 0) > 60_000;
    try {
      const updated = await invoke<View>('summarize', { path, model });
      onview(updated);
      onstatus(long ? `${t.summarized} · ${t.longTranscript}` : t.summarized);
    } catch (e) {
      onstatus(isFailure(e) && e.code === 'cancelled' ? t.cancelled : errorText(e));
    } finally {
      busy = false;
      busyPath = '';
    }
  }

  /** Keep what the user typed over the summary. */
  export async function flush() {
    if (!view || mine || draft.trim() === view.summary) return;
    try {
      onview(await invoke<View>('edit', { path: view.path, edit: { kind: 'summary', text: draft } }));
    } catch (e) {
      onstatus(errorText(e));
    }
  }

  async function copy() {
    await navigator.clipboard.writeText(shown);
    onstatus(t.copied);
  }
</script>

<Section title={t.summary} grow>
  <div class="muted small">{t.summaryHint}</div>
  <div class="row">
    <select aria-label={t.ollamaModel} value={model} disabled={busy || !models.length} onchange={(e) => onmodel((model = e.currentTarget.value))}>
      {#if !models.length}<option value={model}>{t.noOllamaModels}</option>{/if}
      {#each models as name (name)}<option value={name}>{name}</option>{/each}
    </select>
    <button class="icon" title={t.refresh} aria-label={t.refresh} disabled={busy} onclick={refresh}><Glyph name="refresh" /></button>
    {#if busy}
      <Button label={t.stop} onclick={() => invoke('cancel_summary')} />
    {:else}
      <Button label={t.summarize} disabled={!view || !view.segments.length || !models.length} onclick={summarize} />
    {/if}
  </div>
  {#if problem}<div class="problem">{problem}</div>{/if}
  <textarea
    aria-label={t.summary}
    placeholder={t.summaryPlaceholder}
    value={shown}
    readonly={mine}
    disabled={!view}
    oninput={(e) => (draft = e.currentTarget.value)}
    onblur={flush}
  ></textarea>
  <div class="row end">
    <Button label={t.copySummary} disabled={!shown} onclick={copy} />
    <Button label={t.saveSummary} disabled={!view || !draft.trim() || mine} onclick={onsave} />
  </div>
</Section>

<style>
  .small {
    font-size: var(--text-label);
  }
  .row {
    display: flex;
    gap: var(--inline-gap);
  }
  .row.end {
    justify-content: flex-end;
  }
  select {
    flex: 1;
    min-width: 0;
    height: var(--control-height);
    padding: 0 8px;
    background: var(--field-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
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
  textarea {
    flex: 1;
    min-height: 90px;
    width: 100%;
    resize: none;
    padding: 8px 10px;
    background: var(--inset-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    color: var(--text);
  }
  textarea:focus {
    outline: none;
    border-color: var(--accent);
  }
  .problem {
    color: var(--warning-fore);
    font-size: var(--text-label);
    overflow-wrap: anywhere;
  }
</style>
