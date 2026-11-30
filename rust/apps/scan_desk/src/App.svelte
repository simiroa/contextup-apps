<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { open } from '@tauri-apps/plugin-dialog';
  import { AppFrame, Button, ProgressBar } from '@contextup/web-shell';
  import EngineDialog from './EngineDialog.svelte';
  import FixStep from './FixStep.svelte';
  import Guide from './Guide.svelte';
  import ReviewStep from './ReviewStep.svelte';
  import ScanStep from './ScanStep.svelte';
  import TidyStep from './TidyStep.svelte';
  import { explain, stringsFor } from './strings';
  import { needsCheck, type Health, type Page, type Problem, type Settings, type View } from './types';

  type Step = 'fix' | 'scan' | 'review' | 'tidy';
  const EXTENSIONS = ['png', 'jpg', 'jpeg', 'bmp', 'webp', 'pdf'];
  /** A tray row's height, for drawing only the rows in sight. */
  const ROW = 40;

  let t = $state(stringsFor(null));
  let manual = $state('');
  let view = $state<View | null>(null);
  let step = $state<Step>('fix');
  let selected = $state(0);
  let message = $state('');
  let health = $state<Health | null>(null);
  let engineOpen = $state(false);
  let guideOpen = $state(false);
  let scrollTop = $state(0);
  let trayHeight = $state(400);

  const pages = $derived(view?.job?.pages ?? []);
  const page = $derived(pages.find((p) => p.id === selected) ?? pages[0]);
  const done = $derived(pages.filter((p) => p.status === 'done').length);
  const checks = $derived(pages.filter(needsCheck).length);
  const preparing = $derived(pages.filter((p) => !p.prepared).length);
  const first = $derived(Math.max(0, Math.floor(scrollTop / ROW) - 5));
  const rows = $derived(pages.slice(first, first + Math.ceil(trayHeight / ROW) + 10));
  const engineProblem = $derived<Problem | null>(view?.problem ?? health?.problem ?? null);

  const say = (text: string) => (message = text);
  const fail = (e: unknown) => say(explain(t, e));

  // One refresh at a time; changes that arrive meanwhile cause one more.
  let busy = false;
  let again = false;
  async function refresh() {
    if (busy) {
      again = true;
      return;
    }
    busy = true;
    try {
      do {
        again = false;
        view = await invoke<View>('view');
      } while (again);
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  /** Nothing is picked for the user: until they choose, the guide is offered. */
  const unchosen = (s: Settings) => (s.engine.kind === 'ollama' || s.engine.kind === 'openai') && !s.engine.model;

  async function checkEngine(first = false) {
    if (!view) return;
    const settings = $state.snapshot(view.settings) as Settings;
    if (unchosen(settings)) {
      health = null;
      if (first) guideOpen = true;
      return;
    }
    health = await invoke<Health>('engine_health', { engine: settings.engine });
  }

  async function saveSettings(settings: Settings) {
    try {
      await invoke('save_settings', { settings });
      await refresh();
      health = await invoke<Health>('engine_health', { engine: settings.engine });
    } catch (e) {
      fail(e);
    }
  }

  async function add(paths: string[], newBatch: boolean) {
    if (!paths.length) return;
    try {
      const skipped = await invoke<Problem[]>('add', { paths, newBatch });
      say(skipped.length ? t.skipped(skipped.length, explain(t, skipped[0])) : '');
      if (newBatch) selected = 0;
      step = 'fix';
      await refresh();
    } catch (e) {
      fail(e);
    }
  }

  async function pick(directory: boolean, newBatch = false) {
    const chosen = await open({ multiple: true, directory, filters: directory ? undefined : [{ name: t.pictures, extensions: EXTENSIONS }] });
    if (chosen) await add(Array.isArray(chosen) ? chosen : [chosen], newBatch);
  }

  async function toggle() {
    if (!view?.running && view && unchosen(view.settings)) {
      guideOpen = true;
      return;
    }
    try {
      if (view?.running) await invoke('pause');
      else {
        await invoke('start');
        step = 'scan';
      }
    } catch (e) {
      fail(e);
      checkEngine();
    }
  }

  function choose(p: Page) {
    selected = p.id;
    if (step === 'tidy' || (step !== 'fix' && needsCheck(p))) step = 'review';
  }

  function duration(seconds: number) {
    const minutes = Math.max(1, Math.round(seconds / 60));
    return minutes >= 60 ? t.hours(Math.floor(minutes / 60), minutes % 60) : t.minutes(minutes);
  }

  function status(p: Page): [string, string] {
    if (p.status === 'failed') return [t.failed, 'bad'];
    if (p.status === 'reading') return [t.reading, 'now'];
    if (p.status === 'done') return needsCheck(p) ? [t.check, 'warn'] : [t.done, 'good'];
    if (!p.prepared) return [t.looking, 'idle'];
    return p.flags.length ? [t.check, 'warn'] : [t.waiting, 'idle'];
  }

  const name = (p: Page) => p.source.split(/[\\/]/).pop() + (p.pdfPage === null ? '' : ` · ${p.pdfPage + 1}`);

  $effect(() => {
    let stop = () => {};
    let stopDrop = () => {};
    let gone = false;
    listen('changed', refresh).then((un) => (gone ? un() : (stop = un)));
    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === 'drop') add(event.payload.paths, false);
      })
      .then((un) => (gone ? un() : (stopDrop = un)));
    return () => {
      gone = true;
      stop();
      stopDrop();
    };
  });

  invoke<{ lang: string | null; manual: string }>('app_info').then(async (info) => {
    t = stringsFor(info.lang);
    manual = info.manual;
    await refresh();
    await checkEngine(true);
  });
</script>

<AppFrame title={t.title} {manual} status={message || (preparing ? t.preparing(preparing) : (view?.job?.output ?? ''))}>
  {#if view}
    <div class="top">
      <nav>
        {#each [['fix', t.stepFix], ['scan', t.stepScan], ['review', checks ? `${t.stepReview} ${checks}` : t.stepReview], ['tidy', t.stepTidy]] as [id, label] (id)}
          <button class="step" aria-current={step === id} disabled={!page} onclick={() => (step = id as Step)}>{label}</button>
        {/each}
      </nav>
      <span class="grow"></span>
      {#if view.jobs.length}
        <select aria-label={t.batch} value={view.job?.id} onchange={(e) => invoke('open_batch', { id: e.currentTarget.value }).then(() => (selected = 0)).catch(fail)}>
          {#each view.jobs as job (job.id)}<option value={job.id}>{job.name} ({job.pages})</option>{/each}
        </select>
      {/if}
      <Button label={t.newBatch} onclick={() => pick(false, true)} />
      <button class="engine" onclick={() => (guideOpen = true)}>
        <span class="lamp" class:none={unchosen(view.settings)} class:bad={engineProblem} class:warn={view.placement === 'cpu' || view.placement === 'part'}></span>
        {view.settings.engine.kind === 'windows' ? t.windowsOcr : view.settings.engine.kind === 'ppocr' ? t.ppocr : view.settings.engine.model || t.guide}
      </button>
    </div>

    {#if engineProblem}
      <div class="banner error" role="alert">
        <span class="grow">{explain(t, engineProblem)}</span>
        <Button label={t.recheck} onclick={() => checkEngine()} />
        <Button label={t.guide} onclick={() => (guideOpen = true)} />
      </div>
    {:else if view.placement === 'cpu' || view.placement === 'part'}
      <div class="banner warning" role="alert">
        {view.placement === 'cpu' ? t.cpuWarning : t.partWarning}
        {view.secondsLeft !== null ? t.timeLeft(duration(view.secondsLeft)) : ''}
      </div>
    {/if}

    <div class="main">
      <div class="tray">
        <div class="muted">{t.tray} · {pages.length}</div>
        <div class="row">
          <Button label={t.addFiles} onclick={() => pick(false)} />
          <Button label={t.addFolder} onclick={() => pick(true)} />
        </div>
        <div class="list" bind:clientHeight={trayHeight} onscroll={(e) => (scrollTop = e.currentTarget.scrollTop)}>
          <div style:height="{pages.length * ROW}px">
            <div style:transform="translateY({first * ROW}px)">
              {#each rows as p (p.id)}
                {@const [label, tone] = status(p)}
                <button class="entry" aria-current={p.id === page?.id} title={name(p)} onclick={() => choose(p)}>
                  <span class="number">{String(p.id).padStart(4, '0')}</span>
                  <span class="file">{name(p)}</span>
                  <span class="badge {tone}">{label}</span>
                </button>
              {/each}
            </div>
          </div>
        </div>
      </div>

      {#if !page}
        <div class="empty">
          <p>{t.empty}</p>
          <p class="muted">{t.emptyHint}</p>
          <div class="row">
            <Button label={t.addFiles} role="primary" onclick={() => pick(false, true)} />
            <Button label={t.addFolder} onclick={() => pick(true, true)} />
          </div>
        </div>
      {:else if step === 'fix'}
        <FixStep {t} {page} {pages} {say} onselect={(id) => (selected = id)} onscan={() => (step = 'scan')} />
      {:else if step === 'scan'}
        <ScanStep {t} {page} {pages} />
      {:else if step === 'review'}
        <ReviewStep {t} {page} {pages} {say} onselect={(id) => (selected = id)} />
      {:else}
        <TidyStep {t} {view} {say} />
      {/if}
    </div>

    <div class="meter">
      <div class="row muted">
        <span class="grow">{t.progress(done, pages.length, checks)}</span>
        {#if view.secondsLeft !== null}<span>{t.timeLeft(duration(view.secondsLeft))}</span>{/if}
      </div>
      <ProgressBar value={pages.length ? done / pages.length : 0} />
    </div>
  {/if}

  {#snippet actions()}
    <Button label={t.openFolder} disabled={!view?.job} onclick={() => invoke('open_output').catch(fail)} />
    <Button label={view?.running ? t.pause : t.start} role="primary" disabled={!view?.running && (!pages.length || done === pages.length)} onclick={toggle} />
  {/snippet}
</AppFrame>

{#if guideOpen && view}
  <Guide
    {t}
    settings={view.settings}
    {say}
    onclose={() => (guideOpen = false)}
    onsettings={() => {
      guideOpen = false;
      engineOpen = true;
    }}
    onuse={(engine) => {
      guideOpen = false;
      saveSettings({ engine, second: view!.settings.second });
    }}
  />
{/if}

{#if engineOpen && view}
  <EngineDialog
    {t}
    settings={view.settings}
    onclose={() => (engineOpen = false)}
    onsave={(settings) => {
      engineOpen = false;
      saveSettings(settings);
    }}
  />
{/if}

<style>
  .top,
  .row,
  .banner {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  nav {
    display: flex;
    gap: 4px;
    padding: 4px;
    background: var(--surface-bg);
    border-radius: var(--radius-panel);
  }
  .step {
    height: 28px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius-field);
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }
  .step[aria-current='true'] {
    background: var(--selected-bg);
    color: var(--text);
  }
  .step:disabled {
    cursor: default;
    opacity: 0.45;
  }
  select,
  .engine {
    height: var(--control-height);
    max-width: 240px;
    padding: 0 10px;
    background: var(--field-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
  }
  .engine {
    display: inline-flex;
    align-items: center;
    gap: var(--inline-gap);
    cursor: pointer;
    white-space: nowrap;
    overflow: hidden;
  }
  .lamp {
    width: 8px;
    height: 8px;
    flex: none;
    border-radius: 50%;
    background: var(--success-fore);
  }
  .lamp.none {
    background: var(--text-tertiary);
  }
  .lamp.warn {
    background: var(--warning-fore);
  }
  .lamp.bad {
    background: var(--error-fore);
  }
  .banner {
    padding: 8px 12px;
    border-radius: var(--radius-field);
  }
  .banner.error {
    background: var(--error-soft);
    color: var(--error-fore);
  }
  .banner.warning {
    background: var(--warning-soft);
    color: var(--warning-fore);
  }
  .main {
    flex: 1;
    min-height: 0;
    display: flex;
    gap: var(--section-gap);
  }
  .tray {
    width: 230px;
    flex: none;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  .list {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .entry {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
    width: 100%;
    height: 40px;
    padding: 0 8px;
    border: 1px solid transparent;
    border-radius: var(--radius-field);
    background: transparent;
    text-align: left;
    cursor: pointer;
  }
  .entry[aria-current='true'] {
    background: var(--field-bg);
    border-color: var(--accent-fore);
  }
  .number {
    font-family: var(--font-mono);
  }
  .file {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
    font-size: var(--text-caption);
  }
  .badge {
    flex: none;
    padding: 2px 8px;
    border-radius: var(--radius-badge);
    font-size: var(--text-caption);
    background: var(--neutral-soft);
    color: var(--neutral-fore);
  }
  .badge.good {
    background: var(--success-soft);
    color: var(--success-fore);
  }
  .badge.warn {
    background: var(--warning-soft);
    color: var(--warning-fore);
  }
  .badge.now {
    background: var(--accent-soft);
    color: var(--accent-fore);
  }
  .badge.bad {
    background: var(--error-soft);
    color: var(--error-fore);
  }
  .empty {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--inline-gap);
    border: 1px dashed var(--border);
    border-radius: var(--radius-panel);
    text-align: center;
  }
  .empty p {
    margin: 0;
  }
  .meter {
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
</style>
