<script lang="ts">
  import { tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { open as openDialog, save as saveDialog } from '@tauri-apps/plugin-dialog';
  import { AppFrame, Button, Checkbox, Field, FileList, Modal, OutputButton, PopupMenu, ProgressBar, Section } from '@contextup/web-shell';
  import Glyph from './Glyph.svelte';
  import Player from './Player.svelte';
  import SegmentList from './SegmentList.svelte';
  import SummaryPanel from './SummaryPanel.svelte';
  import { stringsFor, type Strings } from './strings';
  import {
    LANGUAGES, fileName, isFailure, megabytes, parentOf,
    type AppInfo, type Format, type Item, type JobEvent, type ModelInfo, type Outcome, type Settings, type View,
  } from './types';

  let t = $state<Strings>(stringsFor(null));
  let info = $state<AppInfo | null>(null);
  let korean = $state(false);
  let settings = $state<Settings>({
    model: '', task: 'transcribe', language: 'Auto', use_gpu: true, output_formats: ['txt'],
    output_dir: '', open_folder_after_run: true, save_session: true, ollama_url: '', ollama_model: '',
  });
  let models = $state<ModelInfo[]>([]);
  let items = $state<Item[]>([]);
  let selected = $state<string[]>([]);
  let mode = $state<'selected' | 'queue'>('selected');
  let more = $state(false);

  let tab = $state<'segments' | 'text'>('segments');
  let draft = $state('');
  let draftFor = '';
  let draftDirty = false;
  let segmentIndex = $state(-1);
  let position = $state(0);
  let search = $state('');
  let matchAt = $state(-1);

  let running = $state(false);
  let cancelling = $state(false);
  let progress = $state(0);
  let status = $state('');
  let confirmFor = $state<Item | null>(null);
  let menu = $state<{ x: number; y: number } | null>(null);
  let summaryBusy = $state(false);

  let player = $state<Player | null>(null);
  let segmentList = $state<SegmentList | null>(null);
  let summary = $state<SummaryPanel | null>(null);
  let editor = $state<HTMLTextAreaElement | null>(null);
  /** Which file of the run is at work, for the status line. */
  let job = { index: 0, total: 0 };

  const currentKey = $derived(selected.length ? selected[selected.length - 1] : (items[0]?.path ?? ''));
  const current = $derived(items.find((i) => i.path === currentKey) ?? null);
  const view = $derived(current?.view ?? null);
  const locked = $derived(Boolean(current?.generating));
  const playing = $derived.by(() => {
    if (!view) return -1;
    const at = position - view.offset_ms / 1000;
    return view.segments.findIndex((s) => s.start <= at + 0.001 && at < s.end - 0.001);
  });
  const rows = $derived(
    items.map((i) => ({
      key: i.path,
      name: i.view.name,
      title: i.path,
      note: note(i),
      tone: tone(i),
    })),
  );
  /** Segment numbers (list tab) or character offsets (text tab) that match the search. */
  const matches = $derived.by(() => {
    const query = search.trim().toLowerCase();
    if (!query || !view) return [] as number[];
    if (tab === 'segments') return view.segments.flatMap((s, i) => (s.text.toLowerCase().includes(query) ? [i] : []));
    const found: number[] = [];
    const text = draft.toLowerCase();
    for (let at = text.indexOf(query); at >= 0; at = text.indexOf(query, at + query.length)) found.push(at);
    return found;
  });
  const selectedModel = $derived(models.find((m) => m.id === settings.model));
  const gpu = $derived(info?.gpu_backend ?? '');
  const outputPlace = $derived(settings.output_dir ? 'custom' : 'source');

  function note(item: Item) {
    if (item.generating) return t.status.generating;
    if (item.error) return item.error;
    const parts = [t.status[item.view.status] ?? item.view.status];
    if (item.view.status === 'review_ready' || item.view.status === 'approved') parts.push(t.confidence[item.view.confidence] ?? '');
    return parts.filter(Boolean).join(' · ');
  }

  function tone(item: Item) {
    if (item.generating) return 'accent' as const;
    if (item.error || item.view.status === 'failed') return 'error' as const;
    if (item.view.status === 'approved') return 'success' as const;
    if (item.view.status === 'needs_retry' || item.view.status === 'no_speech') return 'warning' as const;
    return 'muted' as const;
  }

  function errorText(e: unknown) {
    if (!isFailure(e)) return String(e);
    const message = t.errors[e.code] ?? e.code;
    return e.detail ? `${message}: ${e.detail}` : message;
  }

  function persist() {
    invoke('save_settings', { settings: $state.snapshot(settings) }).catch((e) => (status = errorText(e)));
  }

  /** Put a changed document back in the list. */
  function update(next: View) {
    const item = items.find((i) => i.path === next.path);
    if (item) item.view = next;
    if (draftFor === next.path && !draftDirty) draft = next.text;
    if (next.session_problem) {
      status = next.session_problem.kind === 'unreadable' ? t.sessionUnreadable(next.session_problem.detail) : t.sessionNotSaved(next.session_problem.detail);
    }
  }

  async function addPaths(paths: string[]) {
    const found = await invoke<string[]>('collect_files', { paths });
    const known = new Set(items.map((i) => i.path.toLowerCase()));
    let added = '';
    for (const path of found) {
      if (known.has(path.toLowerCase())) continue;
      known.add(path.toLowerCase());
      try {
        const opened = await invoke<View>('open_file', { path });
        items.push({ path, view: opened, generating: false, error: '' });
        added ||= path;
        if (opened.session_problem) update(opened);
      } catch (e) {
        status = errorText(e);
      }
    }
    if (added && !selected.length) selected = [added];
    if (found.length === 0 && paths.length) status = t.errors.unsupported;
  }

  async function browse() {
    const picked = await openDialog({ multiple: true, title: t.pickTitle, filters: [{ name: t.filterName, extensions: info?.extensions ?? [] }] });
    if (picked) await addPaths(Array.isArray(picked) ? picked : [picked]);
  }

  async function remove(keys: string[]) {
    await flush();
    const gone = new Set(keys.filter((k) => !items.find((i) => i.path === k)?.generating));
    for (const path of gone) await invoke('close_file', { path });
    items = items.filter((i) => !gone.has(i.path));
    selected = [];
  }

  // The text editor follows the selected recording.
  $effect(() => {
    const path = view?.path ?? '';
    const text = view?.text ?? '';
    if (path !== draftFor) {
      const previous = draftFor;
      const pending = draftDirty ? draft : null;
      if (pending !== null && previous) applyText(previous, pending);
      draftFor = path;
      draftDirty = false;
      draft = text;
      segmentIndex = -1;
      matchAt = -1;
    } else if (!draftDirty && draft !== text && document.activeElement !== editor) {
      draft = text;
    }
  });

  async function applyText(path: string, text: string) {
    const item = items.find((i) => i.path === path);
    if (!item || item.generating) return;
    if (!text.trim() && !item.view.segments.length) return;
    if (text === item.view.text) return;
    try {
      update(await invoke<View>('edit', { path, edit: { kind: 'transcript', text } }));
      status = t.textApplied;
    } catch (e) {
      status = errorText(e);
    }
  }

  /** Save what is typed but not applied yet, before anything that reads the document. */
  async function flush() {
    if (draftDirty && draftFor) {
      draftDirty = false;
      await applyText(draftFor, draft);
    }
    // Changed fields of the list and the shift, then wait for them and any edit before.
    segmentList?.commitAll();
    if (view && offsetField && !offsetField.disabled && Number(offsetField.value) !== view.offset_ms) {
      edit({ kind: 'offset', ms: Math.round(Number(offsetField.value) || 0) });
    }
    await saving;
    await summary?.flush();
  }

  let offsetField = $state<HTMLInputElement | null>(null);

  /** Edits run one after another, so closing or exporting can wait for all of them. */
  let saving: Promise<unknown> = Promise.resolve();

  function edit(change: Record<string, unknown>): Promise<boolean> {
    if (!view || locked) return Promise.resolve(false);
    const path = view.path;
    const done = saving.then(async () => {
      try {
        update(await invoke<View>('edit', { path, edit: change }));
        return true;
      } catch (e) {
        status = errorText(e);
        await tick();
        segmentList?.restore();
        return false;
      }
    });
    saving = done;
    return done;
  }

  async function setTab(next: 'segments' | 'text') {
    await flush();
    tab = next;
    matchAt = -1;
    if (next === 'text') draft = view?.text ?? '';
  }

  async function step(direction: 1 | -1) {
    if (!matches.length) return;
    matchAt = matchAt < 0 ? (direction > 0 ? 0 : matches.length - 1) : (matchAt + direction + matches.length) % matches.length;
    const at = matches[matchAt];
    if (tab === 'segments') {
      segmentIndex = at;
      segmentList?.reveal(at);
    } else if (editor) {
      editor.focus();
      editor.setSelectionRange(at, at + search.trim().length);
      // Bring the selection into view.
      const line = draft.slice(0, at).split('\n').length - 1;
      editor.scrollTop = Math.max(0, line * parseFloat(getComputedStyle(editor).lineHeight) - editor.clientHeight / 2);
    }
  }

  function stamp(seconds: number) {
    const ms = Math.max(0, Math.round(seconds * 1000));
    const two = (n: number) => String(n).padStart(2, '0');
    return `[${two(Math.floor(ms / 3_600_000))}:${two(Math.floor(ms / 60_000) % 60)}:${two(Math.floor(ms / 1000) % 60)}.${String(ms % 1000).padStart(3, '0')}] `;
  }

  async function insertTime() {
    if (tab === 'segments') {
      await edit({ kind: 'insert', at: position });
      return;
    }
    if (!editor) return;
    const { selectionStart, selectionEnd } = editor;
    const mark = stamp(position);
    draft = draft.slice(0, selectionStart) + mark + draft.slice(selectionEnd);
    draftDirty = true;
    await tick();
    editor.focus();
    editor.setSelectionRange(selectionStart + mark.length, selectionStart + mark.length);
  }

  function options() {
    return {
      provider: 'whisper',
      model: settings.model,
      task: settings.task,
      device: gpu && settings.use_gpu ? 'cuda' : 'cpu',
      language: settings.language,
      output_formats: settings.output_formats.length ? $state.snapshot(settings.output_formats) : ['txt'],
    };
  }

  const handMade = (v: View) => v.segments.some((s) => !s.is_generated);

  function targets() {
    if (mode === 'selected') return current ? [current] : [];
    // Reviewed and hand-edited transcripts are never redone by "all".
    return items.filter((i) => ['queued', 'failed', 'needs_retry'].includes(i.view.status) && !handMade(i.view));
  }

  async function run(confirmed = false) {
    if (running) return;
    await flush();
    const list = targets();
    if (!list.length) {
      status = items.length ? t.nothingToRun : t.noSelection;
      return;
    }
    const first = list[0].view;
    if (mode === 'selected' && !confirmed && first.segments.length && (first.status === 'approved' || first.dirty || handMade(first))) {
      confirmFor = list[0];
      return;
    }
    confirmFor = null;
    running = true;
    cancelling = false;
    progress = 0;
    let done = 0;
    let failed = 0;
    let silent = 0;
    let note = '';
    const written: string[] = [];
    await listening;
    for (let index = 0; index < list.length && !cancelling; index++) {
      const item = list[index];
      if (!items.includes(item)) continue;
      job = { index, total: list.length };
      item.generating = true;
      item.error = '';
      status = t.reading(item.view.name);
      try {
        const request = {
          path: item.path,
          options: options(),
          output_dir: settings.output_dir || null,
          save_session: settings.save_session,
        };
        const outcome = await invoke<Outcome>('generate', { request });
        item.generating = false;
        draftDirty = draftFor === item.path ? false : draftDirty;
        update(outcome.view);
        if (draftFor === item.path) draft = outcome.view.text;
        written.push(...outcome.written);
        if (outcome.view.status === 'no_speech') {
          silent++;
          note = t.silent(item.view.name);
        } else {
          done++;
          note = t.done(item.view.name, outcome.view.segments.length);
        }
        if (outcome.write_error) note = t.writeFailed(outcome.write_error);
        else if (outcome.written.length) note = `${note} · ${t.written(outcome.written.map(fileName).join(', '))}`;
        if (outcome.fell_back_to_cpu) note = `${note} · ${t.fellBack}`;
      } catch (e) {
        item.generating = false;
        if (isFailure(e) && e.code === 'cancelled') {
          cancelling = true;
        } else {
          failed++;
          item.error = errorText(e);
          note = `${item.view.name}: ${item.error}`;
          await invoke<View>('open_file', { path: item.path }).then(update).catch(() => {});
        }
      } finally {
        item.generating = false;
        progress = (index + 1) / list.length;
      }
    }
    running = false;
    models = await invoke<ModelInfo[]>('list_models');
    if (cancelling) status = t.cancelled;
    else if (list.length === 1) status = note;
    else status = failed ? t.doneWithIssues(done + silent, list.length) : t.doneQueue(done, list.length);
    const cancelled = cancelling;
    cancelling = false;
    progress = cancelled ? 0 : 1;
    if (!cancelled && !failed && settings.open_folder_after_run && written.length) {
      invoke('reveal_folder', { path: parentOf(written[0]) }).catch((e) => (status = errorText(e)));
    }
  }

  function cancel() {
    cancelling = true;
    status = t.cancelling;
    invoke('cancel_job');
  }

  function onJob(event: JobEvent) {
    if (cancelling) return;
    const name = fileName(event.path);
    const total = job.total || 1;
    const at = (fraction: number) => (job.index + fraction) / total;
    if (event.stage === 'download') {
      const percent = Math.round((event.done / Math.max(1, event.total)) * 100);
      status = t.downloading(settings.model, percent, megabytes(event.done), megabytes(event.total));
      progress = event.done / Math.max(1, event.total);
    } else if (event.stage === 'decode') {
      status = t.reading(name);
      progress = at(0);
    } else if (event.stage === 'transcribe') {
      status = t.transcribing(job.index + 1, total, name, Math.round(event.fraction * 100));
      progress = at(event.fraction);
    } else {
      status = t.saving;
    }
  }

  let listening: Promise<unknown>;
  $effect(() => {
    const stop = listen<JobEvent>('job', (e) => onJob(e.payload));
    listening = stop;
    return () => void stop.then((un) => un());
  });

  // Typed text is applied before the window goes.
  $effect(() => {
    const win = getCurrentWindow();
    const stop = win.onCloseRequested(async (event) => {
      event.preventDefault();
      try {
        await flush();
      } finally {
        await win.destroy();
      }
    });
    return () => void stop.then((un) => un());
  });

  invoke<AppInfo>('app_info').then(async (v) => {
    korean = Boolean(v.lang?.toLowerCase().startsWith('ko'));
    t = stringsFor(v.lang);
    info = v;
    settings = v.settings;
    models = v.models;
    status = !v.cpu_supported ? t.noCpu : v.has_ffmpeg ? t.ready : t.noFfmpeg;
    await addPaths(v.files);
  });

  function formats() {
    return (settings.output_formats.length ? settings.output_formats : ['txt']).map((f) => f.toUpperCase()).join(', ');
  }

  function setFormat(format: Format, on: boolean) {
    const next = new Set(settings.output_formats);
    if (on) next.add(format);
    else next.delete(format);
    settings.output_formats = (['srt', 'vtt', 'txt'] as Format[]).filter((f) => next.has(f));
    persist();
  }

  async function exportNow() {
    await flush();
    if (!view) return;
    try {
      const done = await invoke<{ view: View; written: string[] }>('export_files', {
        path: view.path,
        formats: settings.output_formats.length ? $state.snapshot(settings.output_formats) : ['txt'],
      });
      update(done.view);
      status = t.written(done.written.map(fileName).join(', '));
    } catch (e) {
      status = errorText(e);
    }
  }

  async function saveAs(kind: string, suffix: string, extension: string) {
    await flush();
    if (!view) return;
    const folder = settings.output_dir || view.folder;
    const stem = view.name.replace(/\.[^.]*$/, '');
    const target = await saveDialog({
      defaultPath: `${folder.replace(/[\\/]$/, '')}\\${stem}${suffix}`,
      filters: [{ name: extension.toUpperCase(), extensions: [extension] }],
    });
    if (!target) return;
    try {
      await invoke('save_as', { path: view.path, kind, target });
      status = t.written(fileName(target));
    } catch (e) {
      status = errorText(e);
    }
  }

  async function copyTranscript() {
    await flush();
    if (!view) return;
    await navigator.clipboard.writeText(view.text);
    status = t.copied;
  }

  const menuItems = $derived([
    { label: t.exportNow(formats()), onselect: exportNow, disabled: !view?.segments.length },
    { separator: true },
    { label: t.saveAs('SRT'), onselect: () => saveAs('srt', '.srt', 'srt'), disabled: !view?.segments.length },
    { label: t.saveAs('VTT'), onselect: () => saveAs('vtt', '.vtt', 'vtt'), disabled: !view?.segments.length },
    { label: t.saveAs('TXT'), onselect: () => saveAs('txt', '.txt', 'txt'), disabled: !view?.segments.length },
    { label: t.saveNotes, onselect: () => saveAs('markdown', '.md', 'md'), disabled: !view || (!view.segments.length && !view.summary) },
    { separator: true },
    { label: t.copyTranscript, onselect: copyTranscript, disabled: !view?.segments.length },
  ]);

  function openMenu(event: MouseEvent) {
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    menu = { x: box.left, y: box.bottom + 4 };
  }

  async function chooseFolder() {
    const picked = await openDialog({ directory: true, title: t.outputFolder, defaultPath: settings.output_dir || undefined });
    if (typeof picked === 'string' && picked) {
      settings.output_dir = picked;
      persist();
    }
  }

  function setPlace(key: string) {
    if (key === 'source') {
      settings.output_dir = '';
      persist();
    }
  }

  async function reveal() {
    const path = settings.output_dir || (view ? view.folder : '');
    if (!path) {
      status = t.noFolder;
      return;
    }
    try {
      await invoke('reveal_folder', { path });
    } catch (e) {
      status = String(e);
    }
  }

  function onWindowKey(event: KeyboardEvent) {
    const target = event.target as HTMLElement;
    if (event.key === ' ' && !target.closest('input, textarea, select, button, [role="option"], [role="menu"], [role="dialog"]')) {
      event.preventDefault();
      player?.toggle();
    }
  }
</script>

<svelte:window onkeydown={onWindowKey} />

<AppFrame title={t.title} {status} manual={info?.manual ?? ''}>
  <div class="columns">
    <div class="column left">
      <div class="list-area">
        <Section title={t.queue} grow>
          <div class="files">
            <FileList items={rows} bind:selected disabled={false} label={t.queue} emptyText={t.dropHint}
              addLabel={t.addFiles} removeLabel={t.removeFiles} onadd={browse} onremove={remove} ondropfiles={addPaths} />
          </div>
          {#if items.length}<div class="muted small">{t.count(items.length)}</div>{/if}
        </Section>
      </div>

      <div class="options-area">
      <Section title={t.options}>
        <Field label={t.model}>
          <select class="select" bind:value={settings.model} onchange={persist} disabled={running}>
            <option value="" disabled>{t.pickModel}</option>
            {#each models as model (model.id)}
              <option value={model.id}>{t.models[model.id] ?? model.id}</option>
            {/each}
          </select>
        </Field>
        {#if selectedModel}<div class="muted small">{t.modelNote(megabytes(selectedModel.size), selectedModel.installed)}</div>{/if}
        <Field label={t.language}>
          <select class="select" bind:value={settings.language} onchange={persist} disabled={running}>
            {#each LANGUAGES as [code, en, ko] (code)}
              <option value={code}>{code === 'Auto' ? t.auto : korean ? ko : en}</option>
            {/each}
          </select>
        </Field>
        <button class="more" aria-expanded={more} onclick={() => (more = !more)}>
          <Glyph name={more ? 'up' : 'down'} size={14} />{t.more}
        </button>
        {#if more}
          <Field label={t.task}>
            <select class="select" bind:value={settings.task} onchange={persist} disabled={running}>
              {#each ['transcribe', 'translate'] as task (task)}<option value={task}>{t.tasks[task]}</option>{/each}
            </select>
          </Field>
          {#if gpu}
            <Checkbox label={t.useGpu(gpu)} bind:checked={settings.use_gpu} onchange={persist} />
          {/if}
          <div class="muted small">{t.formats}</div>
          <div class="formats">
            {#each ['srt', 'vtt', 'txt'] as format (format)}
              <Checkbox label={format.toUpperCase()} checked={settings.output_formats.includes(format as Format)}
                onchange={(on) => setFormat(format as Format, on)} />
            {/each}
          </div>
          <Checkbox label={t.openAfter} bind:checked={settings.open_folder_after_run} onchange={persist} />
          <Checkbox label={t.saveSession} bind:checked={settings.save_session} onchange={persist} />
        {/if}
      </Section>
      </div>
    </div>

    <div class="column center">
      <div class="heading">
        <span class="name" title={view?.path}>{view?.name ?? t.noSelection}</span>
        {#if view}
          <span class="badge {view.status}">{current?.generating ? t.status.generating : t.status[view.status]}</span>
          <span class="muted small facts" title={view.dirty ? t.unsaved : undefined}>
            {[
              view.segments.length ? t.entries(view.segments.length, view.issues.length) : '',
              view.language ? t.detected(view.language, Math.round(view.language_probability * 100)) : '',
              view.dirty ? t.unsaved : '',
            ].filter(Boolean).join(' · ')}
          </span>
        {/if}
      </div>

      <Player bind:this={player} bind:position {view} {t} {errorText} />

      <div class="toolbar">
        <div class="tabs" role="tablist">
          <button role="tab" aria-selected={tab === 'segments'} onclick={() => setTab('segments')}>{t.segmentsTab}</button>
          <button role="tab" aria-selected={tab === 'text'} onclick={() => setTab('text')}>{t.textTab}</button>
        </div>
        <input class="field search" type="search" placeholder={t.search} aria-label={t.search} bind:value={search}
          oninput={() => (matchAt = -1)} onkeydown={(e) => e.key === 'Enter' && step(e.shiftKey ? -1 : 1)} />
        <span class="muted small count">{search.trim() ? `${matchAt >= 0 ? matchAt + 1 : 0}/${matches.length}` : ''}</span>
        <button class="icon" title={t.prevMatch} aria-label={t.prevMatch} disabled={!matches.length} onclick={() => step(-1)}><Glyph name="up" /></button>
        <button class="icon" title={t.nextMatch} aria-label={t.nextMatch} disabled={!matches.length} onclick={() => step(1)}><Glyph name="down" /></button>
        <!-- Keeps the focus (and the cursor) in the text editor. -->
        <button class="icon" title={tab === 'text' ? t.insertTime : t.insertLine} aria-label={tab === 'text' ? t.insertTime : t.insertLine}
          disabled={!view || locked} onmousedown={(e) => tab === 'text' && e.preventDefault()} onclick={insertTime}><Glyph name={tab === 'text' ? 'clock' : 'plus'} /></button>
        {#if tab === 'segments'}
          <button class="icon" title={t.split} aria-label={t.split} disabled={segmentIndex < 0 || locked} onclick={() => edit({ kind: 'split', index: segmentIndex })}><Glyph name="split" /></button>
          <button class="icon" title={t.merge} aria-label={t.merge} disabled={segmentIndex < 0 || !view || segmentIndex >= view.segments.length - 1 || locked}
            onclick={() => edit({ kind: 'merge', index: segmentIndex })}><Glyph name="merge" /></button>
          <button class="icon" title={t.remove} aria-label={t.remove} disabled={segmentIndex < 0 || locked}
            onclick={async () => { if (await edit({ kind: 'delete', index: segmentIndex })) segmentIndex = -1; }}><Glyph name="trash" /></button>
        {/if}
      </div>

      <div class="editor">
        {#if !view}
          <div class="empty muted">{t.noSelection}</div>
        {:else if tab === 'text'}
          <textarea
            bind:this={editor}
            aria-label={t.textTab}
            placeholder={t.textHint}
            bind:value={draft}
            disabled={locked}
            spellcheck="false"
            oninput={() => (draftDirty = true)}
            onblur={flush}
          ></textarea>
        {:else if view.segments.length}
          <SegmentList bind:this={segmentList} bind:selected={segmentIndex} segments={view.segments} {t} {playing}
            matches={matches} disabled={locked} onedit={edit} onseek={(s) => player?.seek(s + view.offset_ms / 1000)} />
        {:else}
          <div class="empty muted">{view.status === 'no_speech' ? t.silent(view.name) : t.emptyTranscript}</div>
        {/if}
      </div>

      <div class="review">
        <label class="offset small" title={t.offsetHint}>
          {t.offset}
          <input bind:this={offsetField} class="field" type="number" step="100" disabled={!view?.segments.length || locked} value={view?.offset_ms ?? 0}
            onchange={(e) => edit({ kind: 'offset', ms: Math.round(Number(e.currentTarget.value) || 0) })} />
        </label>
        <Button label={t.needsReview} disabled={!view?.segments.length || locked} onclick={async () => { await flush(); edit({ kind: 'needs_review' }); }} />
        <Button label={t.approve} icon="check" disabled={!view?.segments.length || locked || view?.status === 'approved'}
          onclick={async () => { await flush(); edit({ kind: 'approve' }); }} />
        <Button label={t.exportMenu} icon="chevron-down" disabled={!view || locked} onclick={openMenu} />
      </div>
    </div>

    <div class="column right">
      <SummaryPanel bind:this={summary} bind:busy={summaryBusy} bind:model={settings.ollama_model} {view} {t} {errorText}
        onmodel={persist} onview={update} onstatus={(s) => (status = s)} onsave={() => saveAs('summary', '.summary.md', 'md')} />
    </div>
  </div>

  {#if running}
    <ProgressBar value={progress} label={t.status.generating} />
  {/if}

  {#snippet actions()}
    <OutputButton places={[{ key: 'source', label: t.nextToSource }]} place={outputPlace} customDir={settings.output_dir}
      chooseLabel={t.chooseFolder} revealLabel={t.openFolder} onplace={setPlace} onchoose={chooseFolder} onreveal={reveal} />
    <select class="select mode" aria-label={t.runMode} title={t.runMode} bind:value={mode} disabled={running}>
      <option value="selected">{t.modeSelected}</option>
      <option value="queue">{t.modeQueue}</option>
    </select>
    <Button label={t.cancel} disabled={!running || cancelling} onclick={cancel} />
    <Button role="primary" label={mode === 'queue' ? t.runQueue : t.runSelected} disabled={running || !items.length || !settings.model || !info?.cpu_supported} onclick={() => run()} />
  {/snippet}
</AppFrame>

{#if menu}
  <PopupMenu x={menu.x} y={menu.y} items={menuItems} label={t.exportMenu} onclose={() => (menu = null)} />
{/if}

{#if confirmFor}
  <Modal title={t.replaceTitle} width={420} closeLabel={t.keep} onclose={() => (confirmFor = null)}>
    <p>{t.replaceBody(confirmFor.view.name)}</p>
    {#snippet actions()}
      <Button label={t.keep} onclick={() => (confirmFor = null)} />
      <Button role="primary" label={t.replace} onclick={() => run(true)} />
    {/snippet}
  </Modal>
{/if}

<style>
  /* Korean wraps between words, not inside them. */
  :global(#app) {
    word-break: keep-all;
    overflow-wrap: break-word;
  }
  .columns {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 232px minmax(0, 1fr) 272px;
    gap: var(--section-gap);
  }
  /* Narrow windows give the room to the middle column. */
  @media (max-width: 1100px) {
    .columns {
      grid-template-columns: 200px minmax(0, 1fr) 232px;
    }
  }
  .column {
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: var(--section-gap);
  }
  /* The list keeps a usable height; long options scroll the column instead of covering it. */
  .column.left {
    overflow: auto;
  }
  .list-area {
    flex: 1 0 190px;
    display: flex;
    flex-direction: column;
  }
  .options-area {
    flex: none;
  }
  .column.center {
    gap: var(--inline-gap);
  }
  .files {
    flex: 1;
    min-height: 120px;
    display: flex;
  }
  .select {
    width: 100%;
    height: var(--control-height);
    padding: 0 8px;
    background: var(--field-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
  }
  .select.mode {
    width: auto;
  }
  .select:disabled {
    opacity: 0.45;
  }
  .small {
    font-size: var(--text-label);
  }
  .more {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: var(--label-gap);
    padding: 2px 0;
    border: 0;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }
  .formats {
    display: flex;
    gap: var(--row-gap);
  }
  .heading {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
    min-width: 0;
  }
  .name {
    font-size: var(--text-strong);
    font-weight: 600;
    flex: 0 1 auto;
    min-width: 96px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .facts {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .badge {
    flex: none;
    padding: 1px 10px;
    border-radius: var(--radius-badge);
    background: var(--neutral-soft);
    color: var(--neutral-fore);
    font-size: var(--text-label);
  }
  .badge.review_ready {
    background: var(--accent-soft);
    color: var(--accent-fore);
  }
  .badge.approved {
    background: var(--success-soft);
    color: var(--success-fore);
  }
  .badge.needs_retry,
  .badge.no_speech {
    background: var(--warning-soft);
    color: var(--warning-fore);
  }
  .badge.failed {
    background: var(--error-soft);
    color: var(--error-fore);
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-wrap: wrap;
  }
  .tabs {
    display: flex;
    padding: 2px;
    gap: 2px;
    background: var(--inset-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
  }
  .tabs button {
    height: calc(var(--control-height) - 6px);
    padding: 0 10px;
    border: 0;
    border-radius: var(--radius-inner);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }
  .tabs button[aria-selected='true'] {
    background: var(--selected-bg);
    color: var(--text);
  }
  /* One row down to the minimum window width. */
  .search {
    flex: 1 1 0;
    width: auto;
    min-width: 52px;
  }
  .count {
    min-width: 22px;
    text-align: right;
  }
  .icon {
    width: 30px;
    height: var(--control-height);
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
    background: var(--surface-subtle);
    cursor: pointer;
  }
  .icon:hover:not(:disabled) {
    background: var(--hover-bg);
  }
  .icon:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .editor {
    flex: 1;
    min-height: 120px;
    display: flex;
    flex-direction: column;
    background: var(--inset-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    overflow: hidden;
  }
  .editor textarea {
    flex: 1;
    width: 100%;
    resize: none;
    padding: 8px 10px;
    border: 0;
    background: transparent;
    color: var(--text);
    line-height: 20px;
  }
  .editor textarea:focus {
    outline: none;
  }
  .empty {
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: var(--group-padding);
    text-align: center;
  }
  .review {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--inline-gap);
  }
  .offset {
    margin-right: auto;
    display: inline-flex;
    align-items: center;
    gap: var(--label-gap);
    color: var(--text-secondary);
    white-space: nowrap;
  }
  .offset input {
    width: 72px;
  }
  p {
    margin: 0;
  }
</style>
