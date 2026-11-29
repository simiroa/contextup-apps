<script lang="ts">
  // The review page of one product. In edit mode the same page's values become inputs.
  import { Button, Icon } from '@contextup/web-shell';
  import type { ProductPageData, Remark, Source } from './api';
  import { autoRemarkText, autoVerdict, categoryName, label, oneDecimal, priceOf, tone } from './format';
  import Glyph from './Glyph.svelte';
  import Photo from './Photo.svelte';
  import SpecRow from './SpecRow.svelte';
  import type { Strings } from '../strings';

  let { page, editing, t, actions }: {
    page: ProductPageData;
    editing: boolean;
    t: Strings;
    actions: {
      rename: (name: string) => void;
      verdict: (text: string) => void;
      notes: (text: string) => void;
      spec: (spec: string, input: string) => Promise<void>;
      addRemark: (kind: 'pro' | 'con', text: string) => void;
      removeRemark: (kind: 'pro' | 'con', index: number, text: string) => void;
      chooseImage: () => void;
      removeImage: () => void;
      readCapture: () => void;
      deleteProduct: () => void;
    };
  } = $props();

  const product = $derived(page.product);
  const template = $derived(page.template);
  const price = $derived(priceOf(template, product.specs, t));
  const verdict = $derived(product.verdict?.text || autoVerdict(page, t));
  const cat = $derived(categoryName(template, t));

  type Item = { text: string; source: Source | 'auto' | 'missing'; index?: number };

  const own = (list: Remark[]): Item[] => list.map((r, index) => ({ text: r.text, source: r.source, index }));
  const pros = $derived<Item[]>([
    ...page.remarks.pros.map((r) => ({ text: autoRemarkText(template, product.specs, r.spec, r.score, true, t), source: 'auto' as const })),
    ...own(product.pros),
  ]);
  const cons = $derived.by<Item[]>(() => {
    const unknown = page.remarks.unknown.map((id) => label(template.specs.find((s) => s.id === id)?.label, t));
    // A mostly empty product would drown the list in "unknown": above three, one line names them.
    const missing = unknown.length > 3 ? [t.unknownSpecs(unknown.length, unknown.join(', '))] : unknown.map((name) => t.unknownSpec(name));
    return [
      ...page.remarks.cons.map((r) => ({ text: autoRemarkText(template, product.specs, r.spec, r.score, false, t), source: 'auto' as const })),
      ...own(product.cons),
      ...missing.map((text) => ({ text, source: 'missing' as const })),
    ];
  });

  const sources = $derived(
    (['you', 'capture', 'ai'] as Source[])
      .map((kind) => ({ kind, count: Object.values(product.specs).filter((v) => v.source === kind && v.value !== null).length }))
      .filter((s) => s.count),
  );

  let newPro = $state('');
  let newCon = $state('');

  function add(kind: 'pro' | 'con') {
    const text = (kind === 'pro' ? newPro : newCon).trim();
    if (!text) return;
    actions.addRemark(kind, text);
    if (kind === 'pro') newPro = '';
    else newCon = '';
  }

  const sourceLabel = (s: Item['source']) => (s === 'auto' ? t.autoSource : s === 'missing' ? t.missing : t.sourceName[s]);
</script>

<article>
  {#if editing}
    <div class="banner" data-noexport>
      <Glyph name="pencil" />
      <span>{t.editing(product.name)}</span>
      <span class="from-capture"><Button label={t.captureButton} onclick={actions.readCapture} /></span>
    </div>
  {/if}

  <header class="hero">
    <div class="picture">
      <div class="frame" role="img" aria-label={page.image ? product.name : t.noImage(product.name)}>
        <Photo image={page.image} icon={template.icon} size={72} />
      </div>
      {#if editing}
        <div class="row" data-noexport>
          <Button label={t.chooseImage} onclick={actions.chooseImage} />
          {#if page.image}<Button role="ghost" icon="trash-2" title={t.removeImage} onclick={actions.removeImage} />{/if}
        </div>
      {/if}
    </div>

    <div class="headline">
      <span class="eyebrow accent">{label(template.name, t)}</span>
      {#if editing}
        <input class="field title-input" data-noexport value={product.name} aria-label={t.name} onchange={(e) => (e.currentTarget.value.trim() ? actions.rename(e.currentTarget.value) : (e.currentTarget.value = product.name))} />
      {:else}
        <h1>{product.name}</h1>
      {/if}
      {#if price}<span class="price">{price}</span>{/if}
      {#if editing}
        <label class="stack" data-noexport>
          <span class="muted small">{t.verdictField}</span>
          <textarea class="field" placeholder={t.verdictPlaceholder} value={product.verdict?.text ?? ''} onchange={(e) => actions.verdict(e.currentTarget.value)}></textarea>
        </label>
      {:else}
        <p class="verdict">{verdict}</p>
        <span class="verdict-source muted">
          <span class="chip-source {product.verdict?.source === 'ai' ? 'ai' : ''}">{sourceLabel(product.verdict?.source ?? 'auto')}</span>
        </span>
      {/if}
    </div>

    <div class="panel usages">
      <span class="eyebrow">{t.goodFor}</span>
      {#each page.usages as usage (usage.id)}
        <div class="usage">
          <span class="usage-text">
            <span class="usage-head">
              <b>{label(usage.label, t)}</b>
              <span class="muted small">{usage.complete || !usage.count ? t.coverage(usage.have, usage.count) : t.incompleteCoverage(usage.have, usage.count)}</span>
            </span>
            <span class="bar ink-{tone(usage.score, !usage.complete)}"><i style:width="{(usage.score ?? 0) * 10}%"></i></span>
          </span>
          <span class="score tone-{tone(usage.score, !usage.complete)}">{oneDecimal(usage.score)}</span>
        </div>
      {:else}
        <span class="muted">{t.noUsages}</span>
      {/each}
    </div>
  </header>

  <div class="remarks">
    {#each [{ kind: 'pro' as const, head: t.pros, items: pros, empty: t.noPros }, { kind: 'con' as const, head: t.cons, items: cons, empty: t.noCons }] as side (side.kind)}
      <section class="side {side.kind}">
        <span class="eyebrow mark-color">{side.head}</span>
        {#each side.items as item}
          <div class="remark">
            <b class="mark-color">{side.kind === 'pro' ? '+' : '−'}</b>
            <span class="text">{item.text}</span>
            <span class="remark-source" class:ai={item.source === 'ai'} class:warn={item.source === 'missing'}>{sourceLabel(item.source)}</span>
            {#if editing && item.index !== undefined}
              <button class="plain x" data-noexport type="button" title={t.remove} aria-label="{t.remove}: {item.text}" onclick={() => actions.removeRemark(side.kind, item.index!, item.text)}>
                <Icon name="x" size={12} />
              </button>
            {/if}
          </div>
        {:else}
          <span class="muted">{side.empty}</span>
        {/each}
        {#if editing}
          <div class="row" data-noexport>
            {#if side.kind === 'pro'}
              <input class="field" placeholder={t.addPro} aria-label={t.addPro} bind:value={newPro} onkeydown={(e) => e.key === 'Enter' && add('pro')} />
            {:else}
              <input class="field" placeholder={t.addCon} aria-label={t.addCon} bind:value={newCon} onkeydown={(e) => e.key === 'Enter' && add('con')} />
            {/if}
            <Button label={t.add} onclick={() => add(side.kind)} />
          </div>
        {/if}
      </section>
    {/each}
  </div>

  <section class="specs">
    <div class="section-head">
      <h2>{t.specifications}</h2>
      <span class="muted small">{t.scaleNote(cat)}</span>
    </div>
    <div class="groups" class:editing>
      {#each template.groups as group (group.id)}
        {@const rows = template.specs.filter((s) => s.group === group.id)}
        {#if rows.length}
          <div class="group">
            <div class="eyebrow group-head">{label(group.label, t)}</div>
            {#each rows as spec (spec.id)}
              <SpecRow {spec} stored={product.specs[spec.id]} score={page.scores[spec.id]} {editing} {t} onsave={(input) => actions.spec(spec.id, input)} />
            {/each}
          </div>
        {/if}
      {/each}
    </div>
  </section>

  {#if editing || product.notes}
    <section class="notes">
      <span class="eyebrow">{t.notes}</span>
      {#if editing}
        <textarea class="field" data-noexport placeholder={t.notesPlaceholder} aria-label={t.notes} value={product.notes} onchange={(e) => actions.notes(e.currentTarget.value)}></textarea>
      {:else}
        <p>{product.notes}</p>
      {/if}
    </section>
  {/if}

  <section>
    <span class="eyebrow">{t.sources}</span>
    <div class="source-list">
      {#each sources as source (source.kind)}
        <span class="source">
          <span class="chip-source {source.kind}">{t.sourceName[source.kind]}</span>
          <span>{t.sourceText[source.kind]}</span>
          <span class="muted small">{t.valueCount(source.count)}</span>
        </span>
      {:else}
        <span class="muted">{t.noSources}</span>
      {/each}
    </div>
  </section>

  {#if editing}
    <div data-noexport>
      <Button role="danger" icon="trash-2" label={t.deleteProduct} onclick={actions.deleteProduct} />
    </div>
  {/if}
</article>

<style>
  article {
    display: flex;
    flex-direction: column;
    gap: 26px;
    max-width: 1180px;
    width: 100%;
    margin: 0 auto;
    container-type: inline-size;
  }
  .banner {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 14px;
    background: var(--accent-soft);
    border-radius: var(--radius-panel);
  }
  .from-capture {
    margin-left: auto;
    flex: none;
  }
  .hero {
    display: grid;
    grid-template-columns: 260px minmax(0, 1fr) 340px;
    gap: 28px;
    align-items: start;
  }
  @container (max-width: 940px) {
    .hero {
      grid-template-columns: 220px minmax(0, 1fr);
    }
    .usages {
      grid-column: 1 / -1;
    }
  }
  .picture {
    display: flex;
    flex-direction: column;
    gap: var(--inline-gap);
  }
  .frame {
    height: 190px;
    border-radius: 12px;
    overflow: hidden;
  }
  .headline {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }
  h1 {
    margin: 0;
    font-size: 32px;
    font-weight: 600;
    line-height: 1.1;
    overflow-wrap: anywhere;
  }
  .title-input {
    height: 42px;
    font-size: var(--text-h2);
    font-weight: 600;
  }
  .price {
    font-size: 22px;
    font-weight: 600;
  }
  .verdict {
    margin: 0;
    font-size: var(--text-strong);
    line-height: 1.5;
    color: var(--text-secondary);
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  .usages {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .usage {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 44px;
    gap: 10px;
    align-items: center;
  }
  .usage-text {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .usage-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: var(--inline-gap);
  }
  .usage .bar {
    height: 6px;
  }
  .small {
    font-size: var(--text-caption);
  }
  .row {
    display: flex;
    gap: var(--inline-gap);
  }
  .remarks {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 16px;
    align-items: stretch;
  }
  .side {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 16px;
    border-radius: 12px;
  }
  .side.pro {
    background: #15211b;
  }
  .side.con {
    background: #241a16;
  }
  .pro .mark-color {
    color: var(--success-fore);
  }
  .con .mark-color {
    color: var(--warning-fore);
  }
  .remark {
    display: flex;
    gap: 8px;
    align-items: baseline;
  }
  .remark .text {
    flex: 1;
    overflow-wrap: anywhere;
  }
  .remark-source {
    font-size: 10px;
    color: var(--text-muted);
  }
  .remark-source.ai {
    color: var(--ai-fore);
  }
  .remark-source.warn {
    color: var(--warning-fore);
  }
  .x {
    color: var(--text-muted);
    align-self: center;
  }
  .x:hover {
    color: var(--error-fore);
  }
  .section-head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 10px;
  }
  h2 {
    margin: 0;
    font-size: 18px;
    font-weight: 600;
  }
  .groups {
    columns: 2;
    column-gap: 36px;
  }
  /* Edit mode needs the width for inputs and option buttons. */
  .groups.editing {
    columns: 1;
  }
  @container (max-width: 820px) {
    .groups {
      columns: 1;
    }
    .remarks {
      grid-template-columns: 1fr;
    }
  }
  .group {
    break-inside: avoid;
  }
  .group-head {
    padding: 14px 4px 6px;
    border-bottom: 1px solid var(--border);
  }
  .notes {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .notes p {
    margin: 0;
    white-space: pre-wrap;
    color: var(--text-secondary);
  }
  .source-list {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 8px;
  }
  .source {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border-radius: 8px;
    background: var(--card-bg);
    border: 1px solid var(--divider);
  }
</style>
