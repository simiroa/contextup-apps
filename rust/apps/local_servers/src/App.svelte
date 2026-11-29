<script lang="ts">
  // Local Servers: pinned entries on top, running web servers below.
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { AppFrame, Button, Checkbox, Modal, PopupMenu, Section, Well } from '@contextup/web-shell';
  import EntryDialog from './EntryDialog.svelte';
  import LogDialog from './LogDialog.svelte';
  import { stringsFor, type Strings } from './strings';
  import type { AppInfo, Entry, EntryRow, Message, Plan, Server, Snapshot } from './types';

  type Choice = { label: string; value: string; role?: 'primary' | 'secondary' | 'ghost' };
  type Dialog =
    | { kind: 'entry'; title: string; entry: Entry }
    | { kind: 'log'; title: string; id: string }
    | { kind: 'ask'; title: string; text: string; hint: string; choices: Choice[]; resolve: (value: string | null) => void };
  type MenuItem = { label?: string; onselect?: () => void; disabled?: boolean; danger?: boolean; separator?: boolean };

  let t = $state<Strings>(stringsFor(null));
  let manual = $state('');
  let snapshot = $state.raw<Snapshot | null>(null);
  let status = $state('');
  let allPorts = $state(false);
  let selected = $state('');
  let menu = $state.raw<{ x: number; y: number; items: MenuItem[] } | null>(null);
  let dialog = $state.raw<Dialog | null>(null);
  /** Entries started from this window: their page opens as soon as it answers. */
  const openWhenRunning = new Set<string>();

  const entries = $derived(snapshot?.entries ?? []);
  const visible = $derived.by(() => {
    if (!snapshot) return [];
    if (!allPorts) return snapshot.servers.filter((s) => s.is_page);
    // Pages first, then anything else answering HTTP, then the rest, each by port.
    return [...snapshot.servers].sort(
      (a, b) => Number(!a.is_page) - Number(!b.is_page) || Number(!a.is_web) - Number(!b.is_web) || a.port - b.port,
    );
  });

  // ---------------------------------------------------------------- scanning

  function apply(next: Snapshot) {
    snapshot = next;
    for (const entry of next.entries) {
      if (!openWhenRunning.has(entry.id)) continue;
      if (entry.state === 'running' && entry.web && entry.url) {
        openWhenRunning.delete(entry.id);
        openUrl(entry.url);
        status = t.runningAt(entry.name, entry.url);
      } else if (entry.state === 'failed') {
        openWhenRunning.delete(entry.id);
        status = t.failedStatus(entry.name, entry.message ? t.message(entry.message) : '');
      }
    }
  }

  $effect(() => {
    const stops: Array<() => void> = [];
    (async () => {
      const info = await invoke<AppInfo>('app_info');
      t = stringsFor(info.lang);
      document.documentElement.lang = info.lang?.slice(0, 2) ?? 'en';
      manual = info.manual;
      if (info.load_error) status = t.loadFailed(info.load_error);
      stops.push(await listen<Snapshot>('snapshot', (e) => apply(e.payload)));
      stops.push(await listen<string>('scan-error', (e) => (status = t.scanFailed(e.payload))));
      const latest = await invoke<Snapshot | null>('get_snapshot');
      if (latest && !snapshot) apply(latest);
    })();
    return () => stops.forEach((stop) => stop());
  });

  function refresh() {
    invoke('full_refresh');
  }

  // ---------------------------------------------------------------- small actions

  function openUrl(url: string) {
    invoke('open_url', { url }).catch((e) => (status = t.couldNotOpen(t.message(e as Message))));
  }

  function openFolder(path: string) {
    invoke('open_folder', { path }).catch((e) => (status = t.couldNotOpen(t.message(e as Message))));
  }

  function copy(text: string) {
    navigator.clipboard.writeText(text).catch(() => {
      const area = document.createElement('textarea');
      area.value = text;
      document.body.append(area);
      area.select();
      document.execCommand('copy');
      area.remove();
    });
  }

  function ask(title: string, text: string, choices: Choice[], hint = ''): Promise<string | null> {
    return new Promise((resolve) => {
      dialog = { kind: 'ask', title, text, hint, choices, resolve };
    });
  }

  function answer(value: string | null) {
    const current = dialog;
    if (current?.kind !== 'ask') return;
    dialog = null;
    current.resolve(value);
  }

  const tell = (title: string, text: string) => ask(title, text, [{ label: t.ok, value: 'ok', role: 'primary' }]);

  function processLine(server: Server, withPath: boolean) {
    const parts = [server.name || t.unknownProcess, `PID ${server.pid}`];
    if (withPath && server.exe) parts.push(server.exe);
    return parts.join(' · ');
  }

  async function confirmStop(servers: Server[]) {
    const lines = servers.map((s) => `• ${processLine(s, true)}`).join('\n');
    const value = await ask(t.title, t.confirmStop(lines, servers.length), [
      { label: t.cancel, value: 'no', role: 'ghost' },
      { label: t.confirmStopButton, value: 'yes', role: 'primary' },
    ]);
    return value === 'yes';
  }

  async function stopProcess(server: Server, label: string) {
    status = t.stopping(label);
    const stopped = await invoke<boolean>('stop_server', { pid: server.pid, created: server.created });
    status = stopped ? t.stopped(label) : t.couldNotStop(label, String(server.pid));
    return stopped;
  }

  // ---------------------------------------------------------------- pinned entries

  async function startEntry(entry: EntryRow, port: number | null) {
    try {
      await invoke('start_entry', { id: entry.id, port });
    } catch (e) {
      await tell(entry.name, t.couldNotStart(t.message(e as Message)));
      return;
    }
    openWhenRunning.add(entry.id);
    status = t.starting(entry.name, port);
  }

  async function mainAction(entry: EntryRow) {
    if (entry.state === 'running') {
      if (entry.url) openUrl(entry.url);
      return;
    }
    const plan = await invoke<Plan | null>('plan_start', { id: entry.id });
    if (plan) await carryOut(entry, plan);
  }

  async function carryOut(entry: EntryRow, plan: Plan) {
    if (plan.action === 'open') {
      if (entry.url) openUrl(entry.url);
      return;
    }
    if (plan.action === 'cannot') {
      await tell(entry.name, t.message(plan.message));
      return;
    }
    if (plan.action === 'start') {
      await startEntry(entry, plan.port);
      return;
    }
    const holder = plan.action === 'conflict' ? plan.holder : null;
    const text =
      plan.action === 'conflict'
        ? t.conflict(plan.port, holder ? processLine(holder, true) : t.anotherProgram)
        : t.message(plan.message);
    const choices: Choice[] = [{ label: t.cancel, value: 'cancel', role: 'ghost' }];
    if (holder) choices.push({ label: t.stopAndStart(entry.name), value: 'stop' });
    if (plan.alternative) choices.push({ label: t.startOnPort(plan.alternative), value: 'move', role: 'primary' });
    const hint = !plan.alternative && !plan.has_placeholder ? t.placeholderHint : '';
    const value = await ask(entry.name, text, choices, hint);
    if (value === 'move' && plan.alternative) {
      await startEntry(entry, plan.alternative);
    } else if (value === 'stop' && holder && plan.action === 'conflict') {
      if (!holder.launched && !(await confirmStop([holder]))) return;
      if (await stopProcess(holder, holder.label)) await startEntry(entry, plan.port);
    }
  }

  async function stopEntry(entry: EntryRow) {
    if (entry.outside.length && !(await confirmStop(entry.outside))) return;
    openWhenRunning.delete(entry.id);
    status = t.stopping(entry.name);
    const confirmed = entry.outside.map((s) => [s.pid, s.created]);
    const survivors = await invoke<number[]>('stop_entry', { id: entry.id, confirmed });
    status = survivors.length ? t.couldNotStop(entry.name, survivors.join(', ')) : t.stopped(entry.name);
  }

  function showLog(entry: EntryRow) {
    dialog = { kind: 'log', title: t.logTitle(entry.name), id: entry.id };
  }

  async function addEntry() {
    const draft = await invoke<Entry>('new_entry');
    dialog = { kind: 'entry', title: t.addTitle, entry: draft };
  }

  async function editEntry(id: string) {
    const entry = await invoke<Entry | null>('get_entry', { id });
    if (entry) dialog = { kind: 'entry', title: t.editTitle(entry.name), entry };
  }

  async function removeEntry(entry: EntryRow) {
    const value = await ask(t.title, t.removeConfirm(entry.name), [
      { label: t.cancel, value: 'no', role: 'ghost' },
      { label: t.remove, value: 'yes', role: 'primary' },
    ]);
    if (value !== 'yes') return;
    await invoke('remove_entry', { id: entry.id }).catch((e) => (status = t.message(e as Message)));
  }

  function entryDetail(entry: EntryRow) {
    if (entry.state === 'running' && entry.url) {
      const moved = entry.expected_port && !entry.ports.includes(entry.expected_port) ? t.expected(entry.expected_port) : '';
      const where = entry.launched ? t.startedHere : t.startedElsewhere;
      return t.runningDetail(entry.ports.join(', '), moved, where, entry.url);
    }
    return t.states[entry.state] + (entry.message ? ` · ${t.message(entry.message)}` : '');
  }

  function entryMenu(entry: EntryRow, event: MouseEvent) {
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const items: MenuItem[] = [];
    if (entry.url) items.push({ label: t.copyUrl, onselect: () => copy(entry.url!) });
    if (entry.lan_url) items.push({ label: t.copyLanUrl, onselect: () => copy(entry.lan_url!) });
    if (entry.folder) items.push({ label: t.openFolder, onselect: () => openFolder(entry.folder) });
    if (items.length) items.push({ separator: true });
    items.push({ label: t.edit, onselect: () => editEntry(entry.id) });
    if (entry.preset && entry.customized) {
      items.push({ label: t.resetPreset, onselect: () => invoke('reset_preset', { id: entry.id }) });
    }
    items.push({ label: t.remove, onselect: () => removeEntry(entry) });
    menu = { x: rect.right - 190, y: rect.bottom + 2, items };
  }

  // ---------------------------------------------------------------- running list

  function openServer(server: Server) {
    if (!server.is_web) {
      status = t.notAnswering(server.port);
      return;
    }
    openUrl(server.url);
  }

  async function pinServer(server: Server) {
    const draft = await invoke<Entry | null>('pin_draft', { pid: server.pid, port: server.port });
    if (draft) dialog = { kind: 'entry', title: t.pinTitle, entry: draft };
  }

  async function stopServer(server: Server) {
    if (await confirmStop([server])) await stopProcess(server, server.label);
  }

  function serverMenu(server: Server, x: number, y: number) {
    selected = server.key;
    const items: MenuItem[] = [
      { label: t.openInBrowser, disabled: !server.is_web, onselect: () => openUrl(server.url) },
      { label: t.copyUrl, onselect: () => copy(server.url) },
    ];
    if (server.lan_url) items.push({ label: t.copyLanUrl, onselect: () => copy(server.lan_url!) });
    if (server.folder) items.push({ label: t.openFolder, onselect: () => openFolder(server.folder) });
    if (server.command) items.push({ label: t.copyCommand, onselect: () => copy(server.command) });
    items.push(
      { separator: true },
      { label: t.pin, disabled: !server.can_pin, onselect: () => pinServer(server) },
      { label: t.stopProcess, danger: true, onselect: () => stopServer(server) },
    );
    menu = { x, y, items };
  }

  function rowKey(event: KeyboardEvent, server: Server, index: number) {
    const row = event.currentTarget as HTMLElement;
    if (event.key === 'Enter') {
      openServer(server);
    } else if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
      event.preventDefault();
      const rect = row.getBoundingClientRect();
      serverMenu(server, rect.left + 40, rect.bottom);
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const next = visible[index + (event.key === 'ArrowDown' ? 1 : -1)];
      if (!next) return;
      selected = next.key;
      const sibling = event.key === 'ArrowDown' ? row.nextElementSibling : row.previousElementSibling;
      (sibling as HTMLElement | null)?.focus();
    }
  }

  // ---------------------------------------------------------------- window

  function windowKey(event: KeyboardEvent) {
    // The web view's reload would only restart the page; F5 refreshes the list instead.
    if (event.key === 'F5' || (event.ctrlKey && event.key.toLowerCase() === 'r')) {
      event.preventDefault();
      if (!dialog) refresh();
    }
  }

  function windowMenu(event: MouseEvent) {
    // No browser menu, except where text can be pasted or copied.
    if (!(event.target as HTMLElement).closest('input, textarea, pre')) event.preventDefault();
  }
</script>

<svelte:window onkeydown={windowKey} oncontextmenu={windowMenu} />

<AppFrame title={t.title} status={status || (snapshot ? '' : t.scanning)} {manual}>
  <Section>
    {#snippet head()}
      <span>{t.pinned}</span>
      <span class="spacer"></span>
      <span class="tools"><Button label={t.add} onclick={addEntry} /></span>
    {/snippet}
    {#if entries.length}
      <ul class="pinned">
        {#each entries as entry (entry.id)}
          {@const detail = entryDetail(entry)}
          <li data-entry={entry.id} data-state={entry.state}>
            <div class="text">
              <div class="name" title={entry.name}>{entry.name}</div>
              <div class="muted detail" title={detail}>{detail}</div>
            </div>
            {#if entry.has_log}<Button label={t.log} onclick={() => showLog(entry)} />{/if}
            <Button
              label={entry.state === 'running' ? t.open : t.start}
              disabled={!['running', 'stopped', 'failed'].includes(entry.state)}
              onclick={() => mainAction(entry)}
            />
            {#if entry.state === 'running' || entry.state === 'starting'}
              <Button label={t.stop} onclick={() => stopEntry(entry)} />
            {/if}
            <Button role="ghost" title={t.more} onclick={(e) => entryMenu(entry, e)}>
              <span aria-label={t.more}>⋯</span>
            </Button>
          </li>
        {/each}
      </ul>
    {:else if snapshot}
      <p class="muted note">{t.noEntries}</p>
    {/if}
  </Section>

  <Section grow>
    {#snippet head()}
      <span>{t.running}</span>
      <span class="muted count">{snapshot ? t.count(snapshot.pages, snapshot.total) : ''}</span>
      <span class="spacer"></span>
      <span class="tools" title={t.allPortsHint}><Checkbox label={t.allPorts} bind:checked={allPorts} /></span>
      <span class="tools"><Button label={t.refresh} onclick={refresh} /></span>
    {/snippet}
    <div class="list">
      <Well grow padded={false}>
        {#if visible.length}
          <table>
            <colgroup><col /><col class="port-col" /><col class="process-col" /></colgroup>
            <thead>
              <tr><th>{t.colName}</th><th>{t.colPort}</th><th>{t.colProcess}</th></tr>
            </thead>
            <tbody>
              {#each visible as server, index (server.key)}
                <tr
                  data-port={server.port}
                  data-pid={server.pid}
                  class:selected={server.key === selected}
                  class:other={!server.is_page}
                  tabindex={server.key === selected || (!visible.some((v) => v.key === selected) && index === 0) ? 0 : -1}
                  onclick={() => (selected = server.key)}
                  onfocus={() => (selected = server.key)}
                  ondblclick={() => openServer(server)}
                  oncontextmenu={(e) => { e.preventDefault(); serverMenu(server, e.clientX, e.clientY); }}
                  onkeydown={(e) => rowKey(e, server, index)}
                >
                  <td class="server-name" title={server.is_web ? server.url : t.notWeb}>{allPorts && server.probing ? `${server.label} …` : server.label}</td>
                  <td class="secondary">{server.port}</td>
                  <td class="secondary" title={[server.exe, server.command].filter(Boolean).join('\n')}>{processLine(server, false)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        {:else}
          <div class="empty muted">{!snapshot ? t.scanning : allPorts ? t.nothingListening : t.noPages}</div>
        {/if}
      </Well>
    </div>
  </Section>
</AppFrame>

{#if menu}
  <PopupMenu x={menu.x} y={menu.y} items={menu.items} onclose={() => (menu = null)} />
{/if}

{#if dialog?.kind === 'entry'}
  <EntryDialog {t} title={dialog.title} entry={dialog.entry} onclose={() => (dialog = null)} onsaved={() => (dialog = null)} />
{:else if dialog?.kind === 'log'}
  <LogDialog {t} title={dialog.title} id={dialog.id} onclose={() => (dialog = null)} onerror={(why) => (status = t.couldNotOpen(why))} />
{:else if dialog?.kind === 'ask'}
  <Modal title={dialog.title} width={500} closeLabel={t.close} onclose={() => answer(null)}>
    <p class="ask">{dialog.text}</p>
    {#if dialog.hint}<p class="muted note">{dialog.hint}</p>{/if}
    {#snippet actions()}
      {#if dialog?.kind === 'ask'}
        {#each dialog.choices as choice (choice.value)}
          <Button role={choice.role ?? 'secondary'} label={choice.label} onclick={() => answer(choice.value)} />
        {/each}
      {/if}
    {/snippet}
  </Modal>
{/if}

<style>
  .spacer {
    flex: 1;
  }
  .count {
    font-weight: 400;
    font-size: var(--text-label);
  }
  /* Controls in a section heading keep body text, not the heading's weight. */
  .tools {
    display: inline-flex;
    font-weight: 400;
    font-size: var(--text-body);
  }
  .pinned {
    list-style: none;
    margin: 0;
    padding: 0;
    /* Four rows, then scroll, so the server list keeps its room. */
    max-height: 220px;
    overflow: auto;
    flex: none;
  }
  .pinned li {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
    padding: 8px 0;
  }
  .pinned li + li {
    border-top: 1px solid var(--divider);
  }
  .text {
    flex: 1;
    min-width: 0;
  }
  .name {
    font-size: var(--text-strong);
    font-weight: 600;
  }
  .name,
  .detail {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    margin: 0;
  }
  .list {
    flex: 1;
    min-height: 130px;
    display: flex;
    flex-direction: column;
  }
  table {
    width: 100%;
    table-layout: fixed;
    border-collapse: collapse;
  }
  .port-col {
    width: 72px;
  }
  .process-col {
    width: 36%;
  }
  th {
    position: sticky;
    top: 0;
    padding: 8px 12px;
    background: var(--inset-bg);
    border-bottom: 1px solid var(--divider);
    text-align: left;
    font-size: var(--text-label);
    font-weight: 600;
    color: var(--text-secondary);
  }
  td {
    height: 32px;
    padding: 0 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  tbody tr {
    cursor: default;
  }
  tbody tr + tr td {
    border-top: 1px solid var(--divider);
  }
  tbody tr:hover {
    background: var(--hover-bg);
  }
  tbody tr.selected {
    background: var(--selected-bg);
  }
  tbody tr:focus-visible {
    outline: 2px solid var(--accent-fore);
    outline-offset: -2px;
  }
  /* One strong text level per row: the name. */
  .secondary,
  .other .server-name {
    color: var(--text-muted);
  }
  tbody tr.selected td.server-name,
  tbody tr.selected td.secondary {
    color: var(--text);
  }
  .empty {
    height: 100%;
    min-height: 100px;
    padding: var(--group-padding) 24px;
    display: flex;
    align-items: center;
    justify-content: center;
    text-align: center;
  }
  .ask {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }
</style>
