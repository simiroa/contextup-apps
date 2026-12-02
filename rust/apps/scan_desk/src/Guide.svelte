<script lang="ts">
  // The choices side by side: what each reads well and badly, what it needs, and a button to
  // get it. Nothing downloads until that button is pressed.
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { Button, Modal, ProgressBar } from '@contextup/web-shell';
  import { explain, type Strings } from './strings';
  import type { Download, Engine, Offer, Settings } from './types';

  let { t, settings, say, onclose, onuse, onsettings }: {
    t: Strings;
    settings: Settings;
    say: (message: string) => void;
    onclose: () => void;
    onuse: (engine: Engine) => void;
    onsettings: () => void;
  } = $props();

  let offers = $state<Offer[]>([]);
  let progress = $state<Download | null>(null);
  let problem = $state('');

  const refresh = () => invoke<Offer[]>('offers').then((v) => (offers = v)).catch((e) => say(explain(t, e)));
  const percent = $derived(progress && progress.total ? Math.floor((100 * progress.done) / progress.total) : 0);

  $effect(() => {
    let stop = () => {};
    let gone = false;
    listen<Download>('download', (event) => {
      if (!event.payload.finished) {
        progress = event.payload;
        return;
      }
      progress = null;
      const failed = event.payload.problem;
      problem = failed && failed.kind !== 'cancelled' ? explain(t, failed) : '';
      refresh();
    }).then((un) => (gone ? un() : (stop = un)));
    refresh();
    return () => {
      gone = true;
      stop();
    };
  });

  function get(offer: Offer) {
    problem = '';
    progress = { id: offer.id, done: 0, total: offer.size, finished: false, problem: null };
    invoke('download', { id: offer.id }).catch((e) => {
      progress = null;
      problem = explain(t, e);
    });
  }

  const size = (bytes: number) => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.round(bytes / 1e6)} MB`);
  const current = (offer: Offer) => !offer.addon && settings.engine.kind === offer.kind && (offer.kind !== 'ollama' || settings.engine.model === offer.model);
  const engine = (offer: Offer): Engine => ({ kind: offer.kind, model: offer.kind === 'ollama' ? offer.model : 'ko', url: '' });
</script>

<Modal title={t.guide} {onclose} closeLabel={t.close} width={760}>
  <p class="muted">{t.guideIntro}</p>
  {#if problem}<p class="bad" role="alert">{problem}</p>{/if}
  {#each offers as offer (offer.id)}
    {@const card = t.cards[offer.id]}
    <section class:current={current(offer)}>
      <header>
        <strong>{card.name}</strong>
        <span class="muted">{card.licence}</span>
        <span class="grow"></span>
        {#if current(offer)}<span class="badge">{t.inUse}</span>{:else if offer.installed && offer.size}<span class="badge">{t.installed}</span>{/if}
      </header>
      <div class="muted">{card.needs}</div>
      <div>＋ {card.good}</div>
      <div class="weak">－ {card.bad}</div>
      <footer>
        {#if progress?.id === offer.id}
          <div class="grow" aria-live="polite">
            <div class="muted">{t.downloading(percent)}</div>
            <ProgressBar value={percent / 100} />
          </div>
          <Button label={t.cancel} onclick={() => invoke('cancel_download')} />
        {:else if offer.unavailable}
          <span class="muted grow">{offer.kind === 'ollama' ? t.needsOllama : explain(t, offer.unavailable)}</span>
        {:else}
          <span class="muted grow">{offer.size ? '' : t.builtIn}</span>
          {#if offer.installed && offer.kind === 'ppocr'}
            <Button label={t.deleteFiles} role="ghost" onclick={() => invoke('delete_downloaded', { id: offer.id }).then(refresh).catch((e) => (problem = explain(t, e)))} />
          {/if}
          {#if offer.installed && offer.addon}
            <span class="muted">{t.addonOn}</span>
          {:else if offer.installed}
            <Button label={t.use} role="primary" disabled={current(offer)} onclick={() => onuse(engine(offer))} />
          {:else}
            <Button label={t.download(size(offer.size))} disabled={progress !== null} onclick={() => get(offer)} />
          {/if}
        {/if}
      </footer>
    </section>
  {/each}
  {#snippet actions()}
    <Button label={t.otherEngines} onclick={onsettings} />
    <Button label={t.close} onclick={onclose} />
  {/snippet}
</Modal>

<style>
  p {
    margin: 0;
  }
  section {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: var(--group-padding);
    background: var(--surface-subtle);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
  }
  section.current {
    border-color: var(--accent-fore);
  }
  header,
  footer {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .weak {
    color: var(--text-secondary);
  }
  .badge {
    padding: 2px 8px;
    border-radius: var(--radius-badge);
    font-size: var(--text-caption);
    background: var(--success-soft);
    color: var(--success-fore);
  }
  .bad {
    color: var(--error-fore);
  }
</style>
