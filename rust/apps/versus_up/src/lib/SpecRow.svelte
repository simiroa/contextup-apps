<script lang="ts">
  // One spec on the product page: the value and its score, or in edit mode the input for it.
  // Typed text goes to the service as is; the service converts units and says what it cannot read.
  import type { Spec, SpecValue } from './api';
  import { errorText, isPrice, label, oneDecimal, optionLabel, optionValue, priceDraft, priceReading, shown, tone, unitLabel } from './format';
  import SourceChip from './SourceChip.svelte';
  import type { Strings } from '../strings';

  let { spec, stored, score, editing, t, onsave }: {
    spec: Spec;
    stored: SpecValue | undefined;
    score: number | undefined;
    editing: boolean;
    t: Strings;
    onsave: (input: string) => Promise<void>;
  } = $props();

  const price = $derived(isPrice(spec));
  /** The text an input starts from: the stored number (a price with its currency), or what was
   * typed if it was not read. */
  const current = $derived(!stored ? '' : stored.value === null ? stored.original : price ? priceDraft(stored) : String(stored.value));
  let draft = $state('');
  let error = $state('');
  let input = $state<HTMLInputElement>();

  // Follow the stored value, but never overwrite what is being typed.
  $effect(() => {
    const next = current;
    if (input && document.activeElement === input) return;
    draft = next;
    error = '';
  });

  async function save(text: string) {
    try {
      await onsave(text);
      error = '';
    } catch (e) {
      error = errorText(e, t);
    }
  }

  /** Clicking the chosen option again clears the value. */
  const pick = (value: string) => save(String(stored?.value ?? '') === value ? '' : value);
  const missing = $derived(!stored || stored.value === null);
  const typedDiffers = $derived(spec.type === 'number' && stored && stored.value !== null && stored.original !== String(stored.value));
  /** A price shows how it was read in both currencies, so a won/dollar mix-up is seen at once. */
  const reading = $derived(price && stored ? priceReading(stored, t) : null);
</script>

<div class="spec" class:highlight={editing && missing}>
  <span class="name">{label(spec.label, t)}</span>

  {#if !editing}
    <span class="value" class:missing>{shown(spec, stored, t)}</span>
  {:else if spec.type === 'bool'}
    <span class="seg small" role="group" aria-label={label(spec.label, t)}>
      <button type="button" aria-pressed={stored?.value === true} onclick={() => pick('true')}>{t.yes}</button>
      <button type="button" aria-pressed={stored?.value === false} onclick={() => pick('false')}>{t.no}</button>
    </span>
  {:else if spec.type === 'choice'}
    <span class="seg small" role="group" aria-label={label(spec.label, t)}>
      {#each spec.options ?? [] as option}
        <button type="button" aria-pressed={stored?.value === optionValue(option)} onclick={() => pick(optionValue(option))}>{optionLabel(spec, optionValue(option), t)}</button>
      {/each}
    </span>
  {:else}
    <span class="input-row">
      <input class="field" class:bad={error || (stored && stored.value === null)} class:number={spec.type === 'number'} bind:this={input} bind:value={draft}
        placeholder={t.missing} aria-label={label(spec.label, t)}
        onchange={() => save(draft)}
        onkeydown={(e) => e.key === 'Enter' && e.currentTarget.blur()} />
      {#if spec.type === 'number' && spec.unit}<span class="muted unit">{unitLabel(spec, t)}</span>{/if}
    </span>
  {/if}

  <span class="score-cell ink-{tone(score)}">
    {#if spec.type !== 'text'}
      <span class="bar"><i style:width="{(score ?? 0) * 10}%"></i></span>
      <b>{oneDecimal(score)}</b>
    {/if}
  </span>
  <span class="source"><SourceChip {stored} {t} /></span>

  {#if editing && error}
    <span class="note error" role="alert">{error}</span>
  {:else if editing && reading}
    <span class="note muted">{t.priceRead(reading[0], reading[1])}</span>
  {:else if editing && typedDiffers && stored}
    <span class="note muted">{stored.source === 'you' ? t.typedAs(stored.original) : t.readAs(stored.original)}</span>
  {/if}
</div>

<style>
  .spec {
    display: grid;
    grid-template-columns: 130px minmax(0, 1fr) 96px 72px;
    gap: 4px 12px;
    align-items: center;
    padding: 8px 4px;
    border-bottom: 1px solid var(--divider);
    break-inside: avoid;
  }
  .highlight {
    background: #1d1a14;
  }
  .name {
    color: var(--text-muted);
  }
  .spec > :global(.seg) {
    justify-self: start;
  }
  .value {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .value.missing {
    color: var(--warning-fore);
  }
  .input-row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .field {
    height: 30px;
    padding: 0 8px;
  }
  .field.number {
    max-width: 130px;
  }
  .field.bad {
    border-color: var(--warning);
  }
  .unit {
    flex: none;
  }
  .score-cell {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 16px;
  }
  .score-cell .bar {
    flex: 1;
  }
  .score-cell b {
    width: 26px;
    text-align: right;
    font-size: var(--text-label);
  }
  .source {
    justify-self: end;
  }
  .note {
    grid-column: 2 / -1;
    font-size: var(--text-caption);
  }
  .error {
    color: var(--error-fore);
  }
</style>
