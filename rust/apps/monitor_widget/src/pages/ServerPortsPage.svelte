<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import type { OpenPortItem } from '../types';

  let { ko }: { ko: boolean } = $props();
  let ports = $state<OpenPortItem[]>([]);
  let search = $state('');

  async function refresh() {
    try {
      ports = await invoke<OpenPortItem[]>('get_open_ports');
    } catch {}
  }

  onMount(refresh);

  let filtered = $derived.by(() => {
    const q = search.trim().toLowerCase();
    if (!q) return ports;
    return ports.filter((p) => String(p.port).includes(q) || p.process_name.toLowerCase().includes(q));
  });

  // Killing takes two clicks: the first arms the button for three seconds.
  let armed = $state('');

  async function killPort(pid: number, key: string) {
    if (armed !== key) {
      armed = key;
      setTimeout(() => armed === key && (armed = ''), 3000);
      return;
    }
    armed = '';
    try {
      await invoke('process_action', { pid, action: 'kill' });
      await refresh();
    } catch {}
  }
</script>

<div class="page">
  <div class="head">
    <div class="title-row">
      <span class="title">Servers</span>
      <button class="mini-btn" onclick={refresh}>{ko ? '새로고침' : 'Refresh'}</button>
    </div>
    <input class="search" type="text" bind:value={search} placeholder={ko ? '포트 / 프로세스 검색…' : 'Filter port…'} />
  </div>

  <div class="list">
    {#each filtered as p (`${p.port}-${p.pid}`)}
      <div class="row" title={`${p.process_name} (PID ${p.pid}) ${p.address}`}>
        <span class="port mono">:{p.port}</span>
        <span class="name">{p.process_name}</span>
        <div class="acts">
          <button class="a" title="Open" onclick={() => invoke('open_path', { target: `http://127.0.0.1:${p.port}` })}>↗</button>
          <button class="a del" class:armed={armed === `${p.port}-${p.pid}`} title={ko ? '프로세스 종료 (두 번 클릭)' : 'Kill process (click twice)'} onclick={() => killPort(p.pid, `${p.port}-${p.pid}`)}>{armed === `${p.port}-${p.pid}` ? (ko ? '종료?' : 'Kill?') : '✕'}</button>
        </div>
      </div>
    {/each}
  </div>
</div>

<style>
  .page { height: 100%; padding: 14px 12px 8px 12px; display: flex; flex-direction: column; gap: 6px; overflow: hidden; }
  .head { display: flex; flex-direction: column; gap: 4px; padding-right: 68px; }
  .title-row { display: flex; align-items: center; justify-content: space-between; }
  .title { font-size: 14px; font-weight: 700; color: #ffffff; }
  .mini-btn { border: 1px solid #2d2d34; background: #202026; color: #d8d8df; border-radius: 4px; font-size: 9px; padding: 2px 6px; cursor: pointer; }
  .search { height: 24px; background: #202026; border: 1px solid #2d2d34; border-radius: 4px; padding: 0 7px; font-size: 11px; color: #f0f0f3; }
  .list { flex: 1; overflow-y: auto; display: flex; flex-direction: column; gap: 3px; }
  .row { height: 24px; background: #1a1a1e; border-radius: 4px; padding: 0 6px; display: flex; align-items: center; gap: 6px; }
  .port { font-size: 11px; font-weight: 700; color: #3ba55c; width: 46px; flex-shrink: 0; }
  .name { flex: 1; font-size: 11px; color: #f0f0f3; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .acts { display: flex; gap: 2px; opacity: 0.35; }
  .row:hover .acts { opacity: 1; }
  .a { width: 17px; height: 17px; border: none; border-radius: 3px; background: #2d2d34; color: #f0f0f3; font-size: 10px; cursor: pointer; padding: 0; }
  .a.del:hover { background: #ed4245; color: #fff; }
  .a.del.armed { width: auto; padding: 0 5px; background: #ed4245; color: #fff; }
  .mono { font-family: var(--font-mono); font-variant-numeric: tabular-nums; }
</style>
