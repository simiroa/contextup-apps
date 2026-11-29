<script lang="ts">
  // Reading specs from a screenshot: pick a model and a picture, wait, then accept or reject each
  // proposal with the picture beside it. Nothing is stored before Apply.
  import { onDestroy } from 'svelte';
  import { open as openDialog } from '@tauri-apps/plugin-dialog';
  import { Button, Field } from '@contextup/web-shell';
  import { api, type Capture, type ProductPageData, type Reading, type Spec, type VisionModel } from './api';
  import Dialog from './Dialog.svelte';
  import { errorText, formatStored, formatValue, label, unitLabel } from './format';
  import type { Strings } from '../strings';

  let { page, t, onclose, onapplied, reload }: {
    page: ProductPageData;
    t: Strings;
    onclose: () => void;
    onapplied: (count: number) => void;
    reload: () => void;
  } = $props();

  let models = $state<VisionModel[]>([]);
  let model = $state('');
  let looking = $state(true);
  let reading = $state<{ file: string; seconds: number } | null>(null);
  let capture = $state<Capture | null>(null);
  let message = $state('');
  let ticked = $state<Record<string, boolean>>({});
  let applying = $state(false);
  let zoomed = $state(false);

  // An answer to a request that was stopped or replaced is dropped.
  let ticket = 0;
  let clock: number | undefined;

  async function findModels() {
    looking = true;
    message = '';
    try {
      const found = await api.captureModels();
      models = found.models;
      model = found.chosen ?? '';
      if (!found.models.length) message = t.captureNoModels;
    } catch (e) {
      models = [];
      message = errorText(e, t);
    }
    looking = false;
  }
  findModels();

  async function choose() {
    const picked = await openDialog({ multiple: false, filters: [{ name: t.images, extensions: ['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp'] }] });
    if (typeof picked === 'string') await read(picked);
  }

  async function read(path: string) {
    const mine = ++ticket;
    const started = Date.now();
    message = '';
    ticked = {};
    zoomed = false;
    reading = { file: path.split(/[\\/]/).pop() ?? path, seconds: 0 };
    clock = window.setInterval(() => reading && (reading.seconds = Math.round((Date.now() - started) / 1000)), 1000);
    try {
      const result = await api.captureRead(page.product.id, path, model);
      if (mine !== ticket) return;
      if (result.readings.length) capture = result;
      else message = t.captureNothing;
    } catch (e) {
      if (mine !== ticket) return;
      message = errorText(e, t);
    }
    finish();
  }

  function finish() {
    window.clearInterval(clock);
    reading = null;
  }

  function stop() {
    ticket++;
    finish();
    api.captureCancel();
  }

  onDestroy(() => {
    if (reading) stop();
    ticket++;
  });

  const rows = $derived(
    (capture?.readings ?? []).flatMap((found) => {
      const spec = page.template.specs.find((s) => s.id === found.spec);
      if (!spec) return [];
      const current = page.product.specs[found.spec];
      const has = !!current && current.value !== null;
      const same = has && found.value !== null && current.value === found.value && (current.amount?.value ?? null) === (found.amount?.value ?? null);
      return [{ found, spec, current, has, same, usable: found.value !== null && !same }];
    }),
  );
  const accepted = $derived(rows.filter((row) => row.usable && ticked[row.found.spec]));
  /** What "select new values" ticks: nothing flagged, nothing that would replace a value. */
  const clean = $derived(rows.filter((row) => row.usable && !row.has && !row.found.warning));

  function warningText(spec: Spec, warning: NonNullable<Reading['warning']>) {
    if (warning === 'unit_assumed') return t.captureUnitAssumed(unitLabel(spec, t));
    return warning === 'differs' ? t.captureDiffers : t.captureNotInQuote;
  }

  async function apply() {
    const count = accepted.length;
    applying = true;
    message = '';
    try {
      await api.captureApply(
        page.product.id,
        accepted.map(({ found, current }) => ({ spec: found.spec, input: found.input, quote: found.quote, confidence: found.confidence, expected: current ?? null })),
      );
      onapplied(count);
    } catch (e) {
      message = errorText(e, t);
      applying = false;
      // The rows then compare against what is there now.
      reload();
    }
  }
</script>

<Dialog title={t.captureTitle} {onclose} wide={!!capture} sticky>
  {#if capture}
    <span class="muted small">{t.captureReview(rows.length, capture.model, capture.seconds)}</span>
    <div class="review">
      <button class="plain shot" class:zoomed type="button" title={t.captureZoom} onclick={() => (zoomed = !zoomed)}>
        <img src={capture.image} alt={t.captureImage} />
      </button>
      <ul>
        {#each rows as row (row.found.spec)}
          <li class:off={!row.usable}>
            <label>
              <input type="checkbox" disabled={!row.usable} checked={row.usable && !!ticked[row.found.spec]} onchange={(e) => (ticked[row.found.spec] = e.currentTarget.checked)} />
              <span class="what">
                <span class="head">
                  <span class="muted">{label(row.spec.label, t)}</span>
                  {#if row.found.value !== null}<span class="muted small">{t.captureSure(Math.round(row.found.confidence * 100))}</span>{/if}
                </span>
                {#if row.found.value !== null}
                  <b>{formatValue(row.spec, row.found.value, t, row.found.amount)}</b>
                  {#if row.same}<span class="muted small">{t.captureSame}</span>
                  {:else if row.has}<span class="warn small">{t.captureReplaces(formatStored(row.spec, row.current, t))}</span>{/if}
                {:else}
                  <span class="warn">{errorText(row.found.error, t)}</span>
                {/if}
                {#if row.found.quote}<span class="muted small quote">“{row.found.quote}”</span>{/if}
                {#if row.found.warning}<span class="warn small">{warningText(row.spec, row.found.warning)}</span>{/if}
              </span>
            </label>
          </li>
        {/each}
      </ul>
    </div>
  {:else if reading}
    <span role="status">{t.captureReading(reading.file)}</span>
    <span class="muted small">{t.captureElapsed(reading.seconds)}</span>
  {:else if looking}
    <span class="muted" role="status">{t.captureLooking}</span>
  {:else}
    <span class="muted">{t.captureHelp}</span>
    {#if models.length}
      <Field label={t.captureModel}>
        <select class="field" bind:value={model}>
          {#each models as m (m.name)}
            <option value={m.name}>{m.name}</option>
          {/each}
        </select>
      </Field>
    {/if}
  {/if}
  {#if message}<span class="warn" role="alert">{message}</span>{/if}

  {#snippet buttons()}
    {#if capture}
      <span class="left">
        <Button role="ghost" label={t.captureSelectNew} disabled={!clean.length} onclick={() => clean.forEach((row) => (ticked[row.found.spec] = true))} />
        <Button role="ghost" label={t.captureOther} onclick={() => ((capture = null), (message = ''))} />
      </span>
      <Button role="ghost" label={t.cancel} onclick={onclose} />
      <Button role="primary" label={t.captureApply(accepted.length)} disabled={!accepted.length || applying} onclick={apply} />
    {:else if reading}
      <Button role="ghost" label={t.captureStop} onclick={stop} />
    {:else}
      <Button role="ghost" label={t.cancel} onclick={onclose} />
      {#if !looking && !models.length}
        <Button role="primary" label={t.captureRetry} onclick={findModels} />
      {:else}
        <Button role="primary" label={t.captureChoose} disabled={!model} onclick={choose} />
      {/if}
    {/if}
  {/snippet}
</Dialog>

<style>
  .review {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 12px;
    height: min(560px, calc(100vh - 250px));
  }
  /* A button centres its content; the picture has to start at the top to scroll. */
  .shot {
    min-height: 0;
    overflow: auto;
    display: flex;
    flex-direction: column;
    justify-content: flex-start;
    border: 1px solid var(--divider);
    border-radius: var(--radius-field);
    cursor: zoom-in;
  }
  .shot img {
    display: block;
    flex: none;
    width: 100%;
  }
  .shot.zoomed {
    align-items: flex-start;
    cursor: zoom-out;
  }
  .shot.zoomed img {
    width: auto;
    max-width: none;
  }
  ul {
    margin: 0;
    padding: 0 4px 0 0;
    list-style: none;
    overflow: auto;
  }
  li {
    padding: 8px 2px;
    border-bottom: 1px solid var(--divider);
  }
  li label {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    cursor: pointer;
  }
  li.off label {
    cursor: default;
  }
  li input {
    margin-top: 3px;
    accent-color: var(--accent);
  }
  .what {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    overflow-wrap: anywhere;
  }
  .head {
    display: flex;
    justify-content: space-between;
    gap: var(--inline-gap);
  }
  .small {
    font-size: var(--text-caption);
  }
  .warn {
    color: var(--warning-fore);
  }
  .left {
    margin-right: auto;
    display: flex;
    gap: var(--inline-gap);
  }
  select.field {
    cursor: pointer;
  }
</style>
