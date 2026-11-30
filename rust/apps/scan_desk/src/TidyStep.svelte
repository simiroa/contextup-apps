<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { Button, Checkbox } from '@contextup/web-shell';
  import { explain, type Strings } from './strings';
  import { needsCheck, type View } from './types';

  let { t, view, say }: { t: Strings; view: View; say: (message: string) => void } = $props();

  let ai = $state(false);
  let written = $state('');
  const pages = $derived(view.job?.pages ?? []);
  const left = $derived(pages.filter((p) => p.status !== 'done').length);
  const unchecked = $derived(pages.filter(needsCheck).length);
  const canAsk = $derived(
    (view.settings.engine.kind === 'ollama' || view.settings.engine.kind === 'openai') && !/paddleocr-vl/i.test(view.settings.engine.model),
  );

  async function run() {
    written = '';
    try {
      written = await invoke<string>('tidy_up', { ai: ai && canAsk });
    } catch (e) {
      say(explain(t, e));
    }
  }
</script>

<div class="tidy">
  <h2>{t.tidyTitle}</h2>
  <p class="muted">{t.tidyBody}</p>
  <pre>{view.job?.output}
  pages\p0001.md …
  book.md
  index.md</pre>
  {#if left > 0}<p class="warn">{t.notAllScanned(left)}</p>{/if}
  {#if unchecked > 0}<p class="warn">{t.progress(pages.length - left, pages.length, unchecked)}</p>{/if}
  <Checkbox label={t.aiOutline} bind:checked={ai} disabled={!canAsk} />
  <div class="row">
    <Button label={t.tidyStart} role="primary" disabled={view.tidying || left === pages.length} onclick={run} />
    <Button label={t.openFolder} onclick={() => invoke('open_output').catch((e) => say(String(e)))} />
  </div>
  <p aria-live="polite" class="muted">{view.tidying ? t.tidyBusy : written ? t.tidyDone(written) : ''}</p>
</div>

<style>
  .tidy {
    flex: 1;
    min-width: 0;
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: var(--row-gap);
  }
  h2 {
    margin: 0;
    font-size: var(--text-h2);
  }
  p {
    margin: 0;
  }
  pre {
    margin: 0;
    padding: var(--group-padding);
    background: var(--surface-bg);
    border-radius: var(--radius-panel);
    font-family: var(--font-mono);
    line-height: 1.8;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .warn {
    color: var(--warning-fore);
  }
  .row {
    display: flex;
    gap: var(--inline-gap);
  }
</style>
