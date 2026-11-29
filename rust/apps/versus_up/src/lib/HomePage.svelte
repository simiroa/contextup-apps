<script lang="ts">
  // Saved comparisons and templates, or the product library.
  import { Button } from '@contextup/web-shell';
  import type { Home, ProductCard, Source, Template } from './api';
  import { label, oneDecimal, relativeTime, shown, tone, usageText } from './format';
  import Glyph from './Glyph.svelte';
  import Photo from './Photo.svelte';
  import type { Strings } from '../strings';

  let { home, tab, t, oldProjects, actions }: {
    home: Home;
    tab: 'comparisons' | 'library';
    t: Strings;
    oldProjects: number;
    actions: {
      openComparison: (id: string) => void;
      openProduct: (id: string) => void;
      newComparison: (template: string) => void;
      importOld: () => void;
      dismissImport: () => void;
    };
  } = $props();

  let filter = $state('');
  const templates = $derived(new Map<string, Template>(home.templates.map((x) => [x.id, x])));
  const products = $derived(new Map<string, ProductCard>(home.products.map((x) => [x.id, x])));
  const used = $derived(home.templates.filter((x) => home.products.some((p) => p.template === x.id)));
  const listed = $derived(home.products.filter((p) => !filter || p.template === filter));

  function keys(product: ProductCard): string {
    const template = templates.get(product.template);
    if (!template) return '';
    return product.keys
      .map((id) => {
        const spec = template.specs.find((s) => s.id === id);
        return spec ? shown(spec, product.specs[id], t) : '';
      })
      .join(' · ');
  }
  const sourcesOf = (p: ProductCard) => Object.entries(p.sources) as [Source, number][];
</script>

<div class="home">
  {#if oldProjects > 0}
    <div class="banner">
      <span>{t.importOffer(oldProjects)}</span>
      <Button role="primary" label={t.importNow} onclick={actions.importOld} />
      <Button role="ghost" label={t.importNever} onclick={actions.dismissImport} />
    </div>
  {/if}
  {#if home.problems.length}
    <details class="problems">
      <summary>{t.problems(home.problems.length)}</summary>
      <ul>
        {#each home.problems as problem}<li>{problem}</li>{/each}
      </ul>
    </details>
  {/if}

  {#if tab === 'comparisons'}
    <div class="head">
      <h1 class="page-title">{t.comparisons}</h1>
      <span class="muted">{t.comparisonsHint}</span>
    </div>
    <div class="cards">
      {#each home.comparisons as c (c.id)}
        {@const template = templates.get(c.template)}
        {@const leader = c.leader ? products.get(c.leader.product) : undefined}
        <button class="card-button" type="button" onclick={() => actions.openComparison(c.id)}>
          <span class="card-top">
            <span class="eyebrow accent">{template ? label(template.name, t) : t.unknownTemplate}</span>
            <span class="muted small">{relativeTime(c.updated_at, t)}</span>
          </span>
          <span class="card-name">{c.name}</span>
          <span class="thumbs">
            {#each c.products as id (id)}
              <span class="thumb"><Photo image={products.get(id)?.image} icon={template?.icon ?? 'box'} size={20} /></span>
            {/each}
          </span>
          <span class="leader">
            <span class="score tone-{tone(c.leader?.score)}">{oneDecimal(c.leader?.score)}</span>
            <span class="leader-text">
              <b>{leader?.name ?? t.noLeader}</b>
              <span class="muted small">
                {[c.leader ? t.bestFor(usageText(c.usage ? label(c.usage, t) : t.myCriteria, t)) : '', t.productCount(c.products.length)].filter(Boolean).join(' · ')}
              </span>
            </span>
          </span>
        </button>
      {:else}
        <span class="muted no-cards">{t.noComparisons}</span>
      {/each}
    </div>

    <div class="head start">
      <h2>{t.startNew}</h2>
      <span class="muted small">{t.startNewHint}</span>
    </div>
    <div class="templates">
      {#each home.templates as template (template.id)}
        <button class="card-button tile" type="button" onclick={() => actions.newComparison(template.id)}>
          <Glyph name={template.icon} size={22} />
          <b>{label(template.name, t)}</b>
          <span class="muted small">{t.templateDesc(template.specs.length, template.usages.length)}</span>
        </button>
      {/each}
    </div>
  {:else}
    <div class="head">
      <h1 class="page-title">{t.library}</h1>
      <span class="muted">{t.libraryHint}</span>
    </div>
    <div class="filters">
      <button class="pill" type="button" aria-pressed={filter === ''} onclick={() => (filter = '')}>{t.all} {home.products.length}</button>
      {#each used as template (template.id)}
        <button class="pill" type="button" aria-pressed={filter === template.id} onclick={() => (filter = template.id)}>
          {label(template.name, t)} {home.products.filter((p) => p.template === template.id).length}
        </button>
      {/each}
    </div>
    <div class="list">
      <div class="line header muted small">
        <span></span><span>{t.product}</span><span>{t.category}</span><span>{t.keySpecs}</span><span>{t.specsKnown}</span><span>{t.sources}</span>
      </div>
      {#each listed as product (product.id)}
        {@const template = templates.get(product.template)}
        <button class="line plain item" type="button" onclick={() => actions.openProduct(product.id)}>
          <span class="thumb"><Photo image={product.image} icon={template?.icon ?? 'box'} size={20} /></span>
          <span class="product-name">{product.name}</span>
          <span class="secondary">{template ? label(template.name, t) : t.unknownTemplate}</span>
          <span class="secondary keys">{keys(product)}</span>
          <span class="known">
            <span class="bar {product.known === product.total ? 'ink-great' : 'ink-fair'}"><i style:width="{product.total ? (product.known / product.total) * 100 : 0}%"></i></span>
            <span class="muted small">{product.known}/{product.total}</span>
          </span>
          <span class="chips">
            {#each sourcesOf(product) as [kind, count]}
              <span class="chip-source {kind}">{t.sourceName[kind]} {count}</span>
            {/each}
          </span>
        </button>
      {:else}
        <span class="muted empty">{t.noProducts}</span>
      {/each}
    </div>
  {/if}
</div>

<style>
  .home {
    display: flex;
    flex-direction: column;
    gap: 18px;
    max-width: 1180px;
    width: 100%;
    margin: 0 auto;
  }
  .banner {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--inline-gap);
    padding: 10px 14px;
    background: var(--accent-soft);
    border-radius: var(--radius-panel);
  }
  .banner span {
    flex: 1;
    min-width: 260px;
  }
  .problems {
    color: var(--warning-fore);
  }
  .problems li {
    user-select: text;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 12px;
  }
  .head.start {
    margin-top: 8px;
  }
  h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
  }
  .small {
    font-size: var(--text-caption);
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    gap: 14px;
  }
  .card-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--inline-gap);
  }
  .card-name {
    font-size: 17px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .thumbs {
    display: flex;
    gap: 6px;
    min-height: 36px;
  }
  .thumb {
    width: 52px;
    height: 36px;
    flex: none;
    border-radius: 6px;
    overflow: hidden;
    display: block;
    background: var(--surface-subtle);
  }
  .leader {
    display: flex;
    align-items: center;
    gap: 10px;
    padding-top: 10px;
    border-top: 1px solid var(--divider);
  }
  .leader-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .templates {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
    gap: 10px;
  }
  .tile {
    padding: 12px;
    gap: 4px;
  }
  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .list {
    display: flex;
    flex-direction: column;
  }
  .line {
    display: grid;
    grid-template-columns: 52px minmax(120px, 1fr) 100px minmax(160px, 1.6fr) 130px 120px;
    gap: 14px;
    align-items: center;
    padding: 10px 12px;
    border-bottom: 1px solid var(--divider);
  }
  .header {
    padding-top: 0;
    padding-bottom: 6px;
    border-bottom-color: var(--border);
  }
  .item:hover {
    background: var(--card-bg);
  }
  .product-name {
    font-size: var(--text-strong);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .secondary {
    color: var(--text-secondary);
  }
  .keys {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .known {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .known .bar {
    flex: 1;
    height: 6px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .empty {
    padding: 24px 12px;
  }
  /* The empty note sits in the card grid; span the whole row so it does not wrap at card width. */
  .no-cards {
    grid-column: 1 / -1;
  }
</style>
