<script lang="ts">
  // Up to four products side by side, scored for one usage.
  import { Button, Icon } from '@contextup/web-shell';
  import type { ComparisonPageData } from './api';
  import { categoryName, comparisonVerdict, label, oneDecimal, priceOf, shown, tone, usageText } from './format';
  import Photo from './Photo.svelte';
  import type { Strings } from '../strings';

  let { page, t, diffOnly, collapsed, exporting, actions }: {
    page: ComparisonPageData;
    t: Strings;
    diffOnly: boolean;
    collapsed: Record<string, boolean>;
    /** While the export takes its snapshot every group is open. */
    exporting: boolean;
    actions: {
      open: (id: string) => void;
      remove: (id: string) => void;
      add: (id: string) => void;
      newProduct: () => void;
      level: (spec: string, level: number) => void;
      toggle: (group: string) => void;
    };
  } = $props();

  const template = $derived(page.template);
  const usageName = $derived(page.usage === 'mine' ? t.myCriteria : label(template.usages.find((u) => u.id === page.usage)?.label, t));
  const cat = $derived(categoryName(template, t));
  // The exported page has no empty "add" column.
  const canAdd = $derived(page.columns.length < 4 && !exporting);
  const columns = $derived(`170px repeat(${page.columns.length}, minmax(0, 1fr))${canAdd ? ' minmax(140px, 0.6fr)' : ''}`);
  const counted = $derived(page.rows.filter((r) => r.counted).length);
  const verdict = $derived(comparisonVerdict(page, usageName, t));
  const groups = $derived(
    template.groups
      .map((group) => {
        const all = page.rows.filter((r) => template.specs.find((s) => s.id === r.spec)?.group === group.id);
        const rows = diffOnly ? all.filter((r) => !r.same) : all;
        return { group, rows, allSame: diffOnly && all.length > 0 && rows.length === 0, any: all.length > 0 };
      })
      .filter((g) => g.any),
  );
  const levelOf = (spec: string) => page.comparison.my_weights[spec] ?? 3;
</script>

<article>
  <div class="title">
    <h1 class="page-title">{page.comparison.name}</h1>
    <span class="muted">{t.compareSub(page.columns.length, cat, usageText(usageName, t))}</span>
  </div>

  {#if page.usage === 'mine'}
    <div class="panel sliders">
      {#each page.my_specs as id (id)}
        {@const spec = template.specs.find((s) => s.id === id)}
        {#if spec}
          <label class="slider">
            <span><span>{label(spec.label, t)}</span><b>{t.levels[levelOf(id)]}</b></span>
            <input type="range" min="0" max="5" step="1" value={levelOf(id)} data-noexport onchange={(e) => actions.level(id, Number(e.currentTarget.value))} />
          </label>
        {/if}
      {/each}
    </div>
  {/if}

  <div class="cards" style:grid-template-columns={columns}>
    <div class="lead">
      <span class="eyebrow">{t.bestForHead}</span>
      <span class="usage-name">{usageName}</span>
      <span class="muted small">{t.countedSpecs(counted)}</span>
    </div>
    {#each page.columns as column (column.id)}
      {@const best = column.rank === 1 && page.verdict.tied === 1}
      {@const incomplete = !column.result.complete}
      <div class="product">
        <button class="plain open" type="button" aria-label={t.openProduct(column.name)} onclick={() => actions.open(column.id)}>
          <span class="picture" class:best><Photo image={column.image} icon={template.icon} /></span>
          <span class="name-row">
            <span class="name">{column.name}</span>
            <span class="score tone-{tone(column.result.score, incomplete)}">{oneDecimal(column.result.score)}</span>
          </span>
          <span class="tag-row">
            <span class="price">{priceOf(template, column.specs, t)}</span>
            <span class="tag" class:best class:incomplete>
              {best ? t.bestTag(usageText(usageName, t)) : column.rank && column.rank <= page.verdict.tied ? t.tiedTag : incomplete ? t.incompleteTag : `#${column.rank}`}
            </span>
          </span>
          <span class="muted small">{t.usageCoverage(column.result.have, column.result.count)}</span>
        </button>
        <button class="remove" type="button" data-noexport title={t.removeFromComparison(column.name)} aria-label={t.removeFromComparison(column.name)} onclick={() => actions.remove(column.id)}>
          <Icon name="x" size={12} />
        </button>
      </div>
    {/each}
    {#if canAdd}
      <div class="add" data-noexport>
        <span class="muted small">{t.addProduct}</span>
        <div class="add-list">
          {#each page.addable as product (product.id)}
            <button class="pill" type="button" onclick={() => actions.add(product.id)}>+ {product.name}</button>
          {/each}
        </div>
        <Button role="ghost" label={t.newEllipsis} onclick={actions.newProduct} />
      </div>
    {/if}
  </div>

  <div class="panel sentence">
    <span class="chip-source">{t.auto}</span>
    <span>{verdict}</span>
  </div>

  <div class="table">
    {#each groups as { group, rows, allSame } (group.id)}
      {@const open = exporting || !collapsed[group.id]}
      <div class="group">
        <button class="plain group-head eyebrow" type="button" aria-expanded={open} onclick={() => actions.toggle(group.id)}>
          <span>{open ? '▾' : '▸'}</span>
          <span>{label(group.label, t)}</span>
          {#if allSame}<span class="note">{t.allSame}</span>{/if}
        </button>
        {#if open}
          {#each rows as row (row.spec)}
            {@const spec = template.specs.find((s) => s.id === row.spec)!}
            <div class="line" style:grid-template-columns={columns}>
              <span class="muted">{label(spec.label, t)}{row.counted ? ' •' : ''}</span>
              {#each page.columns as column, i (column.id)}
                {@const cell = row.cells[i]}
                {@const stored = column.specs[spec.id]}
                <span class="cell">
                  <span class="value" class:win={cell?.win} class:missing={!stored || stored.value === null}>
                    {shown(spec, stored, t)}
                    {#if cell?.win}<span class="dot" title={t.bestHere}></span>{/if}
                  </span>
                  {#if spec.type !== 'text'}
                    <span class="bar thin ink-{tone(cell?.score)}"><i style:width="{(cell?.score ?? 0) * 10}%"></i></span>
                  {/if}
                </span>
              {/each}
              {#if canAdd}<span></span>{/if}
            </div>
          {/each}
        {/if}
      </div>
    {/each}
  </div>
</article>

<style>
  article {
    display: flex;
    flex-direction: column;
    gap: 18px;
    max-width: 1180px;
    width: 100%;
    margin: 0 auto;
  }
  .title {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 12px;
  }
  .sliders {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: 14px;
    padding: 12px 14px;
  }
  .slider {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: var(--text-label);
    color: var(--text-secondary);
  }
  .slider > span {
    display: flex;
    justify-content: space-between;
    gap: var(--inline-gap);
  }
  .slider b {
    color: var(--text);
  }
  input[type='range'] {
    accent-color: var(--accent);
    width: 100%;
    margin: 0;
  }
  .cards,
  .line {
    display: grid;
    gap: 16px;
  }
  .cards {
    align-items: end;
  }
  .lead {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-bottom: 6px;
  }
  .usage-name {
    font-size: var(--text-large);
    font-weight: 600;
  }
  .small {
    font-size: var(--text-caption);
  }
  .product {
    position: relative;
    min-width: 0;
  }
  .open {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .picture {
    height: 110px;
    border-radius: 10px;
    border: 2px solid transparent;
    overflow: hidden;
  }
  .picture.best {
    border-color: var(--accent);
  }
  .name-row {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
  }
  .name {
    flex: 1;
    min-width: 0;
    font-size: 15px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .tag-row {
    display: flex;
    justify-content: space-between;
    gap: var(--inline-gap);
    font-size: var(--text-label);
  }
  .price {
    color: var(--text-secondary);
  }
  .tag {
    color: var(--text-muted);
    font-weight: 600;
    text-align: right;
  }
  .tag.best {
    color: var(--accent-fore);
  }
  .tag.incomplete {
    color: var(--warning-fore);
  }
  .remove {
    position: absolute;
    top: 6px;
    right: 6px;
    width: 24px;
    height: 24px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 6px;
    background: var(--app-bg);
    color: var(--text-secondary);
    cursor: pointer;
  }
  .remove:hover {
    background: var(--hover-bg);
    color: var(--text);
  }
  .add {
    align-self: stretch;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 6px;
    padding: 10px;
    border: 1px dashed var(--selected-bg);
    border-radius: 10px;
    min-width: 0;
  }
  .add-list {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    max-height: 96px;
    overflow: auto;
  }
  .add-list .pill {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sentence {
    display: flex;
    gap: 12px;
    align-items: flex-start;
    font-size: var(--text-strong);
    line-height: 1.5;
    padding: 14px 16px;
  }
  .sentence .chip-source {
    margin-top: 1px;
  }
  .group-head {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 14px 0 8px;
    border-bottom: 1px solid var(--border);
  }
  .group-head:hover {
    color: var(--text);
  }
  .note {
    font-weight: 400;
    letter-spacing: 0;
    text-transform: none;
  }
  .line {
    align-items: center;
    padding: 9px 0;
    border-bottom: 1px solid var(--divider);
    break-inside: avoid;
  }
  .cell {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .value {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-secondary);
    overflow-wrap: anywhere;
  }
  .value.win {
    font-weight: 700;
    color: var(--text);
  }
  .value.missing {
    color: var(--warning-fore);
  }
  .dot {
    width: 6px;
    height: 6px;
    flex: none;
    border-radius: 3px;
    background: var(--accent-fore);
  }
  .bar.thin {
    height: 3px;
    max-width: 160px;
  }
</style>
