<script lang="ts">
  import { tick } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import { open as openDialog } from '@tauri-apps/plugin-dialog';
  import { AppFrame, Button, Checkbox, Field, OutputButton } from '@contextup/web-shell';
  import { api, RATE_RANGE, type AppInfo, type ComparisonPageData, type Currency, type Home, type ProductPageData, type Settings } from './lib/api';
  import { snapshot } from './lib/export';
  import { errorText, label } from './lib/format';
  import CaptureDialog from './lib/CaptureDialog.svelte';
  import ComparePage from './lib/ComparePage.svelte';
  import Dialog from './lib/Dialog.svelte';
  import Glyph from './lib/Glyph.svelte';
  import HomePage from './lib/HomePage.svelte';
  import ProductPage from './lib/ProductPage.svelte';
  import { stringsFor, type Strings } from './strings';

  type Route = { page: 'home' } | { page: 'product'; id: string; edit: boolean } | { page: 'compare'; id: string };
  type Dialogs =
    | { kind: 'new-comparison'; template: string; name: string; selected: string[]; added: string }
    | { kind: 'new-product'; template: string; name: string; addTo?: string }
    | { kind: 'rename'; name: string }
    | { kind: 'compare-menu' }
    | { kind: 'capture' }
    | { kind: 'confirm'; title: string; text: string; run: () => Promise<void> }
    | { kind: 'prices'; currency: Currency; rate: string; error: string };

  let t = $state<Strings>(stringsFor(null));
  let info = $state<AppInfo | null>(null);
  const CURRENCIES: Currency[] = ['KRW', 'USD'];
  /** Always saved whole: the service fills a missing field with its default. */
  let settings = $state<Settings>({ output_dir: '', currency: null, krw_per_usd: 1400 });
  let route = $state<Route>({ page: 'home' });
  let trail: Route[] = [];
  let tab = $state<'comparisons' | 'library'>('comparisons');
  let home = $state<Home | null>(null);
  let product = $state<ProductPageData | null>(null);
  let compare = $state<ComparisonPageData | null>(null);
  let status = $state('');
  let dialog = $state<Dialogs | null>(null);
  let diffOnly = $state(false);
  let collapsed = $state<Record<string, boolean>>({});
  let exporting = $state(false);
  let oldProjects = $state(0);
  let place = $state<'downloads' | 'custom'>('downloads');
  let customDir = $state('');
  let scroller = $state<HTMLElement>();

  const shownProduct = $derived(route.page === 'product' && product?.product.id === route.id ? product : null);
  const shownCompare = $derived(route.page === 'compare' && compare?.comparison.id === route.id ? compare : null);
  const outputDir = $derived(place === 'custom' && customDir ? customDir : (info?.downloads_dir ?? ''));
  const pageName = $derived(shownProduct?.product.name ?? shownCompare?.comparison.name ?? '');
  const productComparisons = $derived.by(() => {
    if (!home || !shownProduct) return { open: [], join: [] };
    const { id, template } = shownProduct.product;
    const same = home.comparisons.filter((c) => c.template === template);
    return { open: same.filter((c) => c.products.includes(id)), join: same.filter((c) => !c.products.includes(id) && c.products.length < 4) };
  });

  // ---------------------------------------------------------------- loading

  let latest = 0;
  async function load() {
    const mine = ++latest;
    const at = route;
    try {
      if (at.page === 'home' || dialog) {
        const data = await api.home();
        if (mine === latest) home = data;
      }
      if (at.page === 'product') {
        const data = await api.productPage(at.id);
        if (mine === latest) product = data;
      } else if (at.page === 'compare') {
        const data = await api.comparisonPage(at.id);
        if (mine === latest) compare = data;
      }
    } catch (e) {
      if (mine !== latest) return;
      // Go home first: navigating clears the status line.
      if (at.page !== 'home') goHome();
      status = errorText(e, t);
    }
  }

  async function go(next: Route, remember = true) {
    if (remember) trail.push(route);
    if (next.page === 'compare' && (route.page !== 'compare' || route.id !== next.id)) {
      if (compare?.comparison.id !== next.id) {
        diffOnly = false;
        collapsed = {};
      }
    }
    route = next;
    dialog = null;
    status = '';
    await load();
    scroller?.scrollTo(0, 0);
  }

  function goHome() {
    trail = [];
    go({ page: 'home' }, false);
  }

  function goBack() {
    const previous = trail.pop();
    if (!previous || previous.page === 'home') goHome();
    else go(previous, false);
  }

  /** A change followed by a fresh look; a refusal lands in the status line. */
  async function change(work: () => Promise<unknown>) {
    try {
      await work();
      status = '';
    } catch (e) {
      status = errorText(e, t);
    }
    await load();
  }

  /** The strings for the language, with prices shown the way the settings say. */
  function useSettings(lang: string | null, next: Settings) {
    settings = next;
    const base = stringsFor(lang);
    t = { ...base, money: { currency: next.currency ?? base.money.currency, rate: next.krw_per_usd } };
  }

  async function start() {
    const v = await api.appInfo();
    useSettings(v.lang, v.settings);
    document.documentElement.lang = t.lang;
    info = v;
    oldProjects = v.old_projects;
    customDir = v.settings.output_dir;
    place = customDir ? 'custom' : 'downloads';
    const [what, id, mode] = (v.open ?? '').split(':');
    if (what === 'product' && id) await go({ page: 'product', id, edit: mode === 'edit' });
    else if (what === 'comparison' && id) await go({ page: 'compare', id });
    else {
      if (what === 'library') tab = 'library';
      await load();
    }
  }
  start().catch((e) => (status = errorText(e, t)));

  $effect(() => {
    let stop = () => {};
    listen('library-changed', async () => {
      await load();
      status = t.refreshed;
    }).then((s) => (stop = s));
    return () => stop();
  });

  // ---------------------------------------------------------------- products and comparisons

  async function openNewComparison(template: string, selected: string[] = []) {
    home = await api.home();
    const chosen = home.templates.find((x) => x.id === template);
    if (!chosen) return;
    dialog = { kind: 'new-comparison', template, name: t.defaultComparisonName(label(chosen.name, t)), selected, added: '' };
  }

  async function openNewProduct(template?: string, addTo?: string) {
    home = await api.home();
    dialog = { kind: 'new-product', template: template ?? home.templates[0].id, name: '', addTo };
  }

  async function openCompareMenu() {
    home = await api.home();
    if (!shownProduct) return;
    const { template, id } = shownProduct.product;
    if (productComparisons.open.length || productComparisons.join.length) dialog = { kind: 'compare-menu' };
    else await openNewComparison(template, [id]);
  }

  async function addInDialog() {
    if (dialog?.kind !== 'new-comparison' || !dialog.added.trim()) return;
    const d = dialog;
    try {
      const created = await api.createProduct(d.template, d.added);
      if (d.selected.length < 4) d.selected.push(created.id);
      d.added = '';
      home = await api.home();
    } catch (e) {
      status = errorText(e, t);
    }
  }

  async function createComparison() {
    if (dialog?.kind !== 'new-comparison') return;
    const d = dialog;
    try {
      const created = await api.createComparison(d.template, d.name, d.selected);
      await go({ page: 'compare', id: created.id });
    } catch (e) {
      status = errorText(e, t);
    }
  }

  async function createProduct() {
    if (dialog?.kind !== 'new-product') return;
    const d = dialog;
    try {
      const created = await api.createProduct(d.template, d.name);
      if (d.addTo && compare) await api.updateComparison(d.addTo, { products: [...compare.comparison.products, created.id] });
      await go({ page: 'product', id: created.id, edit: true });
    } catch (e) {
      status = errorText(e, t);
    }
  }

  async function addToComparison(comparison: string, productId: string) {
    const target = home?.comparisons.find((c) => c.id === comparison);
    if (!target) return;
    try {
      await api.updateComparison(comparison, { products: [...target.products, productId] });
      await go({ page: 'compare', id: comparison });
    } catch (e) {
      status = errorText(e, t);
    }
  }

  const productActions = {
    rename: (name: string) => change(() => api.renameProduct(shownProduct!.product.id, name)),
    verdict: (text: string) => change(() => api.setVerdict(shownProduct!.product.id, text)),
    notes: (text: string) => change(() => api.setNotes(shownProduct!.product.id, text)),
    // Refusals go back to the field that was typed in.
    spec: async (spec: string, input: string) => {
      await api.setSpec(shownProduct!.product.id, spec, input);
      status = '';
      await load();
    },
    addRemark: (kind: 'pro' | 'con', text: string) => change(() => api.addRemark(shownProduct!.product.id, kind, text)),
    removeRemark: (kind: 'pro' | 'con', index: number, text: string) => change(() => api.removeRemark(shownProduct!.product.id, kind, index, text)),
    chooseImage: async () => {
      const id = shownProduct!.product.id;
      const picked = await openDialog({ multiple: false, filters: [{ name: t.images, extensions: ['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp'] }] });
      if (typeof picked === 'string') await change(() => api.setImage(id, picked));
    },
    removeImage: () => change(() => api.removeImage(shownProduct!.product.id)),
    readCapture: () => (dialog = { kind: 'capture' }),
    deleteProduct: () => {
      const { id, name } = shownProduct!.product;
      dialog = {
        kind: 'confirm',
        title: t.deleteProduct,
        text: t.deleteProductAsk(name),
        run: async () => {
          await api.deleteProduct(id);
          goHome();
        },
      };
    },
  };

  const compareActions = {
    open: (id: string) => go({ page: 'product', id, edit: false }),
    remove: (id: string) => change(() => api.updateComparison(compare!.comparison.id, { products: compare!.comparison.products.filter((p) => p !== id) })),
    add: (id: string) => change(() => api.updateComparison(compare!.comparison.id, { products: [...compare!.comparison.products, id] })),
    newProduct: () => openNewProduct(compare!.comparison.template, compare!.comparison.id),
    level: (spec: string, level: number) => change(() => api.updateComparison(compare!.comparison.id, { my_weights: { ...compare!.comparison.my_weights, [spec]: level } })),
    toggle: (group: string) => (collapsed[group] = !collapsed[group]),
  };

  const setUsage = (usage: string) => change(() => api.updateComparison(compare!.comparison.id, { usage }));

  async function confirmDialog() {
    if (dialog?.kind !== 'confirm') return;
    const { run } = dialog;
    dialog = null;
    try {
      await run();
    } catch (e) {
      status = errorText(e, t);
    }
  }

  async function renameComparison() {
    if (dialog?.kind !== 'rename') return;
    const { name } = dialog;
    dialog = null;
    await change(() => api.updateComparison(compare!.comparison.id, { name }));
  }

  async function importOld() {
    try {
      const report = await api.importOldProjects();
      oldProjects = 0;
      status = report.failed.length ? t.importFailed(report.failed.join('; ')) : t.imported(report.projects, report.products);
    } catch (e) {
      status = errorText(e, t);
    }
    await load();
  }

  async function dismissImport() {
    oldProjects = 0;
    await change(() => api.dismissImport());
  }

  // ---------------------------------------------------------------- export

  /** The page as it reads in view mode, with every group open; the screen goes back after. */
  async function takeSnapshot() {
    const name = pageName;
    const before = route;
    if (route.page === 'product' && route.edit) route = { ...route, edit: false };
    exporting = true;
    await tick();
    const page = scroller?.querySelector('article');
    const result = page ? snapshot(page, name, t.lang) : null;
    exporting = false;
    route = before;
    return result && { name, result };
  }

  async function exportPage() {
    const taken = await takeSnapshot();
    if (!taken) return;
    try {
      status = t.exported(await api.exportPage(taken.name, taken.result, outputDir));
    } catch (e) {
      status = errorText(e, t);
    }
  }

  async function openInBrowser() {
    const taken = await takeSnapshot();
    if (!taken) return;
    try {
      await api.openInBrowser(taken.name, taken.result);
      status = t.openedInBrowser;
    } catch (e) {
      status = errorText(e, t);
    }
  }

  function saveOutput() {
    const next = { ...settings, output_dir: place === 'custom' ? customDir : '' };
    api.saveSettings(next).then(() => (settings = next), (e) => (status = errorText(e, t)));
  }

  function openPrices() {
    dialog = { kind: 'prices', currency: t.money.currency, rate: String(settings.krw_per_usd), error: '' };
  }

  async function savePrices() {
    if (dialog?.kind !== 'prices') return;
    const d = dialog;
    const rate = Number(d.rate.replace(/,/g, '').trim());
    // The service checks this too; NaN would not even reach it as a number.
    if (!d.rate.trim() || !Number.isFinite(rate) || rate < RATE_RANGE[0] || rate > RATE_RANGE[1]) {
      d.error = t.errors.bad_rate(d.rate.trim());
      return;
    }
    const next: Settings = { ...settings, currency: d.currency, krw_per_usd: rate };
    try {
      await api.saveSettings(next);
    } catch (e) {
      d.error = errorText(e, t);
      return;
    }
    useSettings(info?.lang ?? null, next);
    dialog = null;
    await load();
  }

  async function chooseFolder() {
    const picked = await openDialog({ directory: true, defaultPath: outputDir || undefined, title: t.exportFolder });
    if (typeof picked === 'string' && picked) {
      customDir = picked;
      place = 'custom';
      saveOutput();
    }
  }

  const crumb = $derived.by(() => {
    if (route.page === 'product' && shownProduct) {
      return `${t.library} › ${label(shownProduct.template.name, t)} › ${shownProduct.product.name}`;
    }
    if (route.page === 'compare' && shownCompare) return `${t.comparisons} › ${shownCompare.comparison.name}`;
    return '';
  });
</script>

<AppFrame title="VersusUp" status={status || t.savedAutomatically} manual={info?.manual ?? ''}>
  <div class="toolbar">
    {#if route.page === 'home'}
      <div class="seg" role="group" aria-label="VersusUp">
        <button type="button" aria-pressed={tab === 'comparisons'} onclick={() => (tab = 'comparisons')}>{t.comparisons}</button>
        <button type="button" aria-pressed={tab === 'library'} onclick={() => (tab = 'library')}>{t.library}</button>
      </div>
      <span class="spacer"></span>
      <span class="muted small">{home ? t.productsInLibrary(home.products.length) : ''}</span>
      <Button role="ghost" label={t.currencyButton(t.money.currency, t.money.rate)} onclick={openPrices} />
      <Button role="ghost" icon="folder-open" label={t.templatesFolder} onclick={() => api.revealTemplates()} />
    {:else}
      <button class="back" type="button" onclick={goBack}><Glyph name="back" /> {t.back}</button>
      <span class="muted small crumb">{crumb}</span>
      {#if route.page === 'product'}
        <span class="spacer"></span>
        <div class="seg" role="group">
          <button type="button" aria-pressed={!route.edit} onclick={() => route.page === 'product' && (route = { ...route, edit: false })}>{t.view}</button>
          <button type="button" aria-pressed={route.edit} onclick={() => route.page === 'product' && (route = { ...route, edit: true })}>{t.edit}</button>
        </div>
        <Button label={t.compare} disabled={!shownProduct} onclick={openCompareMenu} />
        <Button role="ghost" label={t.openInBrowser} disabled={!shownProduct} onclick={openInBrowser} />
      {:else if shownCompare}
        <span class="spacer"></span>
        <Button role="ghost" label={t.rename} onclick={() => (dialog = { kind: 'rename', name: shownCompare!.comparison.name })} />
        <Button
          role="ghost"
          icon="trash-2"
          title={t.deleteComparison}
          onclick={() => {
            const { id, name } = shownCompare!.comparison;
            dialog = {
              kind: 'confirm',
              title: t.deleteComparison,
              text: t.deleteComparisonAsk(name),
              run: async () => {
                await api.deleteComparison(id);
                goHome();
              },
            };
          }}
        />
        <Button role="ghost" label={t.openInBrowser} onclick={openInBrowser} />
      {/if}
    {/if}
  </div>

  {#if shownCompare}
    <div class="toolbar usages">
      <span class="muted small">{t.scoreFor}</span>
      {#each shownCompare.template.usages as usage (usage.id)}
        <button class="pill" type="button" aria-pressed={shownCompare.usage === usage.id} onclick={() => setUsage(usage.id)}>{label(usage.label, t)}</button>
      {/each}
      {#if shownCompare.my_specs.length}
        <button class="pill" type="button" aria-pressed={shownCompare.usage === 'mine'} onclick={() => setUsage('mine')}>{t.myCriteria}</button>
      {/if}
      <span class="spacer"></span>
      <Checkbox label={t.diffOnly} bind:checked={diffOnly} />
    </div>
  {/if}

  <div class="scroller" bind:this={scroller}>
    {#if route.page === 'home' && home}
      <HomePage
        {home}
        {tab}
        {t}
        {oldProjects}
        actions={{
          openComparison: (id) => go({ page: 'compare', id }),
          openProduct: (id) => go({ page: 'product', id, edit: false }),
          newComparison: (template) => openNewComparison(template),
          importOld,
          dismissImport,
        }}
      />
    {:else if shownProduct && route.page === 'product'}
      {#key shownProduct.product.id}
        <ProductPage page={shownProduct} editing={route.edit} {t} actions={productActions} />
      {/key}
    {:else if shownCompare}
      <ComparePage page={shownCompare} {t} {diffOnly} {collapsed} {exporting} actions={compareActions} />
    {/if}
  </div>

  {#snippet actions()}
    {#if route.page === 'home'}
      {#if tab === 'library'}
        <Button role="primary" label={t.newProduct} disabled={!home} onclick={() => openNewProduct()} />
      {:else}
        <Button role="primary" label={t.newComparison} disabled={!home} onclick={() => openNewComparison(home!.templates[0].id)} />
      {/if}
    {:else}
      <OutputButton places={[{ key: 'downloads', label: t.downloads }]} {place} {customDir}
        chooseLabel={t.chooseFolder} revealLabel={t.openFolder}
        onplace={(key) => { place = key === 'custom' ? 'custom' : 'downloads'; saveOutput(); }}
        onchoose={chooseFolder} onreveal={() => api.revealFolder(outputDir)} />
      <Button role="primary" icon="download" label={t.exportPage} disabled={!pageName} onclick={exportPage} />
    {/if}
  {/snippet}
</AppFrame>

{#if dialog?.kind === 'new-comparison' && home}
  {@const d = dialog}
  {@const candidates = home.products.filter((p) => p.template === d.template)}
  <Dialog title={t.newComparison} onclose={() => (dialog = null)}>
    <Field label={t.template}>
      <select class="field" value={d.template} onchange={(e) => openNewComparison(e.currentTarget.value)}>
        {#each home!.templates as template (template.id)}
          <option value={template.id}>{label(template.name, t)}</option>
        {/each}
      </select>
    </Field>
    <Field label={t.name}>
      <input class="field" bind:value={d.name} />
    </Field>
    <span class="muted small">{t.pickProducts}</span>
    {#each candidates as p (p.id)}
      <label class="pick">
        <input type="checkbox" checked={d.selected.includes(p.id)} disabled={!d.selected.includes(p.id) && d.selected.length >= 4}
          onchange={(e) => (d.selected = e.currentTarget.checked ? [...d.selected, p.id] : d.selected.filter((id) => id !== p.id))} />
        <span>{p.name}</span>
        <span class="muted small">{p.known}/{p.total}</span>
      </label>
    {:else}
      <span class="muted">{t.noneOfTemplate}</span>
    {/each}
    <div class="row">
      <input class="field" placeholder={t.addNewProduct} aria-label={t.addNewProduct} bind:value={d.added} onkeydown={(e) => e.key === 'Enter' && addInDialog()} />
      <Button label={t.add} disabled={!d.added.trim()} onclick={addInDialog} />
    </div>
    {#snippet buttons()}
      <Button role="ghost" label={t.cancel} onclick={() => (dialog = null)} />
      <Button role="primary" label={t.create} disabled={!d.name.trim()} onclick={createComparison} />
    {/snippet}
  </Dialog>
{:else if dialog?.kind === 'new-product' && home}
  {@const d = dialog}
  <Dialog title={t.newProduct} onclose={() => (dialog = null)}>
    {#if !d.addTo}
      <Field label={t.template}>
        <select class="field" bind:value={d.template}>
          {#each home!.templates as template (template.id)}
            <option value={template.id}>{label(template.name, t)}</option>
          {/each}
        </select>
      </Field>
    {/if}
    <Field label={t.name}>
      <input class="field" bind:value={d.name} onkeydown={(e) => e.key === 'Enter' && createProduct()} />
    </Field>
    {#snippet buttons()}
      <Button role="ghost" label={t.cancel} onclick={() => (dialog = null)} />
      <Button role="primary" label={t.create} disabled={!d.name.trim()} onclick={createProduct} />
    {/snippet}
  </Dialog>
{:else if dialog?.kind === 'compare-menu' && shownProduct}
  {@const id = shownProduct.product.id}
  <Dialog title={t.compare} onclose={() => (dialog = null)}>
    {#each productComparisons.open as c (c.id)}
      <Button label={t.openNamed(c.name)} onclick={() => go({ page: 'compare', id: c.id })} />
    {/each}
    {#each productComparisons.join as c (c.id)}
      <Button label={t.addTo(c.name)} onclick={() => addToComparison(c.id, id)} />
    {/each}
    {#snippet buttons()}
      <Button role="ghost" label={t.cancel} onclick={() => (dialog = null)} />
      <Button role="primary" label={t.newComparison} onclick={() => openNewComparison(shownProduct!.product.template, [id])} />
    {/snippet}
  </Dialog>
{:else if dialog?.kind === 'capture' && shownProduct}
  <CaptureDialog
    page={shownProduct}
    {t}
    onclose={() => (dialog = null)}
    reload={load}
    onapplied={async (count) => {
      dialog = null;
      await load();
      status = t.captureApplied(count);
    }}
  />
{:else if dialog?.kind === 'rename'}
  {@const d = dialog}
  <Dialog title={t.renameComparison} onclose={() => (dialog = null)}>
    <input class="field" aria-label={t.name} bind:value={d.name} onkeydown={(e) => e.key === 'Enter' && renameComparison()} />
    {#snippet buttons()}
      <Button role="ghost" label={t.cancel} onclick={() => (dialog = null)} />
      <Button role="primary" label={t.save} disabled={!d.name.trim()} onclick={renameComparison} />
    {/snippet}
  </Dialog>
{:else if dialog?.kind === 'prices'}
  {@const d = dialog}
  <Dialog title={t.priceSettings} onclose={() => (dialog = null)}>
    <Field label={t.currencyField}>
      <select class="field" bind:value={d.currency}>
        {#each CURRENCIES as c (c)}
          <option value={c}>{t.currencyNames[c]}</option>
        {/each}
      </select>
    </Field>
    <Field label={t.rateField}>
      <input class="field" inputmode="decimal" aria-invalid={!!d.error} bind:value={d.rate} oninput={() => (d.error = '')}
        onkeydown={(e) => e.key === 'Enter' && savePrices()} />
    </Field>
    {#if d.error}<span class="error small" role="alert">{d.error}</span>{/if}
    <span class="muted small">{t.priceNote}</span>
    {#snippet buttons()}
      <Button role="ghost" label={t.cancel} onclick={() => (dialog = null)} />
      <Button role="primary" label={t.save} onclick={savePrices} />
    {/snippet}
  </Dialog>
{:else if dialog?.kind === 'confirm'}
  {@const d = dialog}
  <Dialog title={d.title} onclose={() => (dialog = null)}>
    <span>{d.text}</span>
    {#snippet buttons()}
      <Button role="ghost" label={t.cancel} onclick={() => (dialog = null)} />
      <Button role="danger" icon="trash-2" label={t.delete} onclick={confirmDialog} />
    {/snippet}
  </Dialog>
{/if}

<style>
  .toolbar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--inline-gap);
    flex: none;
  }
  .toolbar.usages {
    margin-top: calc(-1 * var(--inline-gap));
  }
  .spacer {
    flex: 1;
  }
  .small {
    font-size: var(--text-label);
  }
  .error {
    color: var(--error-fore);
  }
  .crumb {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .back {
    height: var(--control-height);
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 0 8px;
    border: 0;
    border-radius: var(--radius-field);
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }
  .back:hover {
    background: var(--hover-bg);
    color: var(--text);
  }
  .scroller {
    flex: 1;
    min-height: 0;
    overflow: auto;
    /* Full-width page with room for the scrollbar inside the window padding. */
    margin: 0 calc(-1 * var(--window-padding));
    padding: 6px var(--window-padding) 12px;
    border-top: 1px solid var(--divider);
  }
  .row {
    display: flex;
    gap: var(--inline-gap);
  }
  .pick {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
    cursor: pointer;
  }
  .pick input {
    accent-color: var(--accent);
  }
  .pick span:nth-child(2) {
    flex: 1;
  }
  select.field {
    cursor: pointer;
  }
</style>
