<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { open as openDialog } from '@tauri-apps/plugin-dialog';
  import { AppFrame, Button, Checkbox, Field, Icon, OutputButton, ProgressBar, Section, Select, Well } from '@contextup/web-shell';
  import { stringsFor, type Strings } from './strings';

  type Settings = { output_dir: string; quality: string; subs: boolean };
  type AppInfo = { version: string; lang: string | null; manual: string; qualities: string[]; settings: Settings; downloads_dir: string };
  type VideoInfo = { title: string; uploader: string; duration: string; extractor: string; thumbnail: string; webpage_url: string; playlist_count: number | null };
  type Status = 'queued' | 'downloading' | 'done' | 'failed' | 'cancelled';
  type Item = { id: number; title: string; url: string; quality: string; subs: boolean; dir: string; status: Status; percent: number; message: string; error?: string };

  let t = $state<Strings>(stringsFor(null));
  let info = $state<AppInfo | null>(null);
  let qualities = $state<string[]>([]);
  let quality = $state('Best Video+Audio');
  let subs = $state(false);
  let customDir = $state('');
  let place = $state<'downloads' | 'custom'>('downloads');

  let url = $state('');
  let analyzing = $state(false);
  let video = $state<VideoInfo | null>(null);
  let failed = $state('');
  let engineError = $state(false);

  let queue = $state<Item[]>([]);
  let running = $state(false);
  let status = $state('');
  let nextId = 1;

  const outputDir = $derived(place === 'custom' && customDir ? customDir : info?.downloads_dir ?? '');
  const current = $derived(queue.find((i) => i.status === 'downloading'));
  const qualityLabels = $derived(qualities.map((q) => t.qualities[q] ?? q));
  const headline = $derived(analyzing ? t.inspecting : failed ? t.analysisFailed : video ? video.title || t.unknownTitle : t.analyzePrompt);
  const detail = $derived.by(() => {
    if (analyzing) return url.trim();
    if (failed) return failed;
    if (!video) return '';
    const parts = video.playlist_count != null ? [video.uploader, t.playlist(video.playlist_count)] : [video.uploader || t.unknownUploader, video.duration || '??:??'];
    return [...parts, video.extractor].filter(Boolean).join(' / ');
  });
  const note = $derived(engineError ? t.engineFailed : analyzing ? t.analyzing : failed ? t.analysisRetry : video ? t.readyToQueue : t.ready);

  function persist() {
    invoke('save_settings', { settings: { output_dir: place === 'custom' ? customDir : '', quality, subs } }).catch(() => {});
  }

  $effect(() => {
    const stops: Array<() => void> = [];
    listen<string>('engine-progress', (e) => (status = e.payload)).then((s) => stops.push(s));
    listen<{ id: number; percent: number }>('download-progress', (e) => {
      const item = queue.find((i) => i.id === e.payload.id);
      if (item && item.status === 'downloading') {
        item.percent = e.payload.percent;
        item.message = `${Math.round(e.payload.percent * 100)}%`;
        status = `${item.title} · ${item.message}`;
      }
    }).then((s) => stops.push(s));
    return () => stops.forEach((s) => s());
  });

  invoke<AppInfo>('app_info').then((v) => {
    t = stringsFor(v.lang);
    status = status || t.preparing;
    info = v;
    qualities = v.qualities;
    quality = v.qualities.includes(v.settings.quality) ? v.settings.quality : v.qualities[0];
    subs = v.settings.subs;
    customDir = v.settings.output_dir;
    place = customDir ? 'custom' : 'downloads';
  });

  // Install yt-dlp/Deno on first use and let yt-dlp update itself once a day, in the background.
  invoke<{ ok: boolean; version: string; note: string }>('prepare_engine').then((r) => {
    engineError = !r.ok;
    status = r.ok ? [t.ready, r.version && `yt-dlp ${r.version}`, r.note].filter(Boolean).join(' · ') : r.note;
  });

  async function analyze() {
    const link = url.trim();
    if (!link || analyzing) return;
    analyzing = true;
    video = null;
    failed = '';
    try {
      video = await invoke<VideoInfo>('analyze', { url: link });
    } catch (e) {
      failed = String(e);
    } finally {
      analyzing = false;
    }
  }

  function enqueue() {
    if (!video) {
      status = t.analyzeFirst;
      return;
    }
    queue.unshift({ id: nextId++, title: video.title || t.unknownTitle, url: video.webpage_url || url.trim(), quality, subs, dir: outputDir, status: 'queued', percent: 0, message: t.queued });
    status = t.added;
    if (!running) runQueue();
  }

  async function runQueue() {
    running = true;
    for (;;) {
      const item = [...queue].reverse().find((i) => i.status === 'queued'); // oldest first
      if (!item) break;
      item.status = 'downloading';
      item.message = t.starting;
      try {
        const outcome = await invoke<string>('download', { request: { id: item.id, url: item.url, quality: item.quality, subs: item.subs, dir: item.dir } });
        if (outcome === 'cancelled') {
          item.status = 'cancelled';
          item.message = t.cancelled;
          status = t.cancelledItem(item.title);
        } else {
          item.status = 'done';
          item.percent = 1;
          item.message = t.complete;
          status = t.finished(item.title);
        }
      } catch (e) {
        item.status = 'failed';
        item.message = t.failed;
        item.error = String(e);
        status = item.error;
      }
    }
    running = false;
  }

  function cancel(item: Item) {
    if (item.status === 'queued') {
      item.status = 'cancelled';
      item.message = t.cancelled;
    } else if (item.status === 'downloading') {
      item.message = t.cancelling;
      invoke('cancel_download', { id: item.id });
    }
  }

  function retry(item: Item) {
    item.status = 'queued';
    item.percent = 0;
    item.message = t.queued;
    item.error = undefined;
    if (!running) runQueue();
  }

  function clearQueue() {
    queue = queue.filter((i) => i.status === 'downloading' || i.status === 'queued');
    if (!queue.length) status = t.ready;
  }

  async function chooseFolder() {
    const picked = await openDialog({ directory: true, defaultPath: outputDir || undefined, title: t.downloadFolder });
    if (typeof picked === 'string' && picked) {
      customDir = picked;
      place = 'custom';
      persist();
    }
  }

  function setPlace(key: string) {
    place = key === 'custom' ? 'custom' : 'downloads';
    persist();
  }

  function setQuality(label: string) {
    quality = qualities[qualityLabels.indexOf(label)] ?? quality;
    persist();
  }

  const tone = (s: Status) => (s === 'done' ? 'success' : s === 'failed' ? 'error' : 'accent');
</script>

<AppFrame title={t.title} {status} manual={info?.manual ?? ''}>
  <Section title={t.sourceUrl}>
    <div class="row">
      <input class="field" placeholder={t.urlPlaceholder} bind:value={url} onkeydown={(e) => e.key === 'Enter' && analyze()} aria-label={t.sourceUrl} />
      <Button icon="search" label={t.analyze} disabled={analyzing || !url.trim()} onclick={analyze} />
    </div>
    <div class="preview">
      <div class="thumb">
        {#if video?.thumbnail}
          <img src={video.thumbnail} alt="" referrerpolicy="no-referrer" />
        {:else}
          <span class="muted">{analyzing ? t.loading : t.noMedia}</span>
        {/if}
      </div>
      <div class="meta">
        <div class="headline">{headline}</div>
        {#if detail}<div class="muted wrap">{detail}</div>{/if}
        <div class="muted">{note}</div>
      </div>
    </div>
  </Section>

  <Section title={t.download}>
    <Field label={t.format}>
      <Select options={qualityLabels} value={t.qualities[quality] ?? quality} onchange={setQuality} />
    </Field>
    <Checkbox label={t.subtitles} bind:checked={subs} onchange={persist} />
  </Section>

  <Section grow>
    {#snippet head()}
      <span>{t.queue}</span>
      <span class="muted count">{queue.length}</span>
      <span class="spacer"></span>
      <Button role="ghost" icon="trash-2" label={t.clear} disabled={!queue.some((i) => i.status !== 'downloading' && i.status !== 'queued')} onclick={clearQueue} />
    {/snippet}
    <Well grow>
      {#if queue.length === 0}
        <div class="empty muted">{t.queueHint}</div>
      {:else}
        <ul class="queue">
          {#each queue as item (item.id)}
            <li>
              <div class="item-head">
                <span class="item-title" title={item.title}>{item.title}</span>
                <span class="item-status {item.status}">{item.message}</span>
                {#if item.status === 'queued' || item.status === 'downloading'}
                  <button class="cancel" title={t.cancel} aria-label="{t.cancel}: {item.title}" onclick={() => cancel(item)}><Icon name="x" size={14} /></button>
                {:else if item.status === 'failed' || item.status === 'cancelled'}
                  <button class="cancel" title={t.retry} aria-label="{t.retry}: {item.title}" onclick={() => retry(item)}><Icon name="refresh-cw" size={14} /></button>
                {/if}
              </div>
              <div class="muted small">{t.qualities[item.quality] ?? item.quality} / {item.subs ? t.subs : t.noSubs}</div>
              {#if item.error}<div class="item-error small">{item.error}</div>{/if}
              <ProgressBar value={item.percent} tone={tone(item.status)} label={item.title} />
            </li>
          {/each}
        </ul>
      {/if}
    </Well>
  </Section>

  <ProgressBar value={current ? current.percent : 0} label={t.currentDownload} />

  {#snippet actions()}
    <OutputButton places={[{ key: 'downloads', label: t.downloads }]} {place} {customDir}
      chooseLabel={t.chooseFolder} revealLabel={t.openFolder}
      onplace={setPlace} onchoose={chooseFolder} onreveal={() => invoke('reveal_folder', { path: outputDir })} />
    <Button role="primary" icon="download" label={t.download} onclick={enqueue} />
  {/snippet}
</AppFrame>

<style>
  .row {
    display: flex;
    gap: var(--inline-gap);
  }
  .preview {
    display: flex;
    gap: var(--row-gap);
  }
  .thumb {
    width: 224px;
    height: 126px;
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--inset-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    overflow: hidden;
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .meta {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  .headline {
    font-size: var(--text-strong);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .wrap {
    overflow-wrap: anywhere;
  }
  .count {
    font-weight: 400;
  }
  .spacer {
    flex: 1;
  }
  .empty {
    height: 100%;
    min-height: 100px;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .queue {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--row-gap);
  }
  .queue li {
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  .item-head {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
  }
  .item-title {
    flex: 1;
    min-width: 0;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .item-status {
    color: var(--text-muted);
    font-size: var(--text-label);
  }
  .item-status.done {
    color: var(--success-fore);
  }
  .item-error {
    color: var(--error-fore);
    overflow-wrap: anywhere;
  }
  .item-status.failed {
    color: var(--error-fore);
  }
  .cancel {
    width: 24px;
    height: 24px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: var(--radius-inner);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }
  .cancel:hover {
    background: var(--hover-bg);
    color: var(--text);
  }
  .small {
    font-size: var(--text-label);
  }
</style>
