<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import type { HardwareSnapshot, ProcessListSnapshot, SpeedTestProgress } from '../types';

  let {
    hw,
    procs,
    ko,
  }: {
    hw: HardwareSnapshot | null;
    procs: ProcessListSnapshot | null;
    ko: boolean;
  } = $props();

  let showSpeed = $state(false);
  let st = $state<SpeedTestProgress>({
    phase: 'idle',
    progress: 0,
    ping_ms: null,
    download_mbps: null,
    upload_mbps: null,
    error: null,
  });
  let running = $derived(st.phase === 'ping' || st.phase === 'download' || st.phase === 'upload');

  onMount(() => {
    let unlisten: (() => void) | undefined;
    listen<SpeedTestProgress>('speedtest-progress', (ev) => {
      st = ev.payload;
    }).then((fn) => (unlisten = fn));
    return () => unlisten?.();
  });

  async function startSpeed() {
    st = { phase: 'ping', progress: 0.05, ping_ms: null, download_mbps: null, upload_mbps: null, error: null };
    try {
      st = await invoke<SpeedTestProgress>('start_speedtest');
    } catch (e) {
      st = { ...st, phase: 'error', error: String(e) };
    }
  }
</script>

<div class="page">
  <div class="head">
    <div class="title-row">
      <span class="title">{showSpeed ? 'Speed Test' : 'Network Usage'}</span>
      <button class="mini-btn" class:on={showSpeed} onclick={() => (showSpeed = !showSpeed)}>
        {showSpeed ? (ko ? '목록' : 'List') : (ko ? '속도 측정' : 'Speed Test')}
      </button>
    </div>
    <div class="sub mono">
      ↓ {(hw?.network.down_mbs ?? 0).toFixed(2)} · ↑ {(hw?.network.up_mbs ?? 0).toFixed(2)} MB/s
    </div>
  </div>

  {#if showSpeed}
    <div class="speed-grid">
      <div class="scard">
        <span class="slbl">Ping</span>
        <span class="sval mono">{st.ping_ms !== null ? st.ping_ms.toFixed(1) : '—'}</span>
        <span class="sunit">ms</span>
      </div>
      <div class="scard">
        <span class="slbl">Down</span>
        <span class="sval mono dl">{st.download_mbps !== null ? st.download_mbps.toFixed(1) : '—'}</span>
        <span class="sunit">Mbps</span>
      </div>
      <div class="scard">
        <span class="slbl">Up</span>
        <span class="sval mono ul">{st.upload_mbps !== null ? st.upload_mbps.toFixed(1) : '—'}</span>
        <span class="sunit">Mbps</span>
      </div>
    </div>
    <div class="bar"><div class="fill" style="width:{Math.round(st.progress * 100)}%"></div></div>
    {#if st.error}<div class="err">{st.error}</div>{/if}
    <div class="s-act">
      {#if running}
        <button class="act-btn danger" onclick={() => invoke('cancel_speedtest')}>{ko ? '중단' : 'Cancel'}</button>
      {:else}
        <button class="act-btn primary" onclick={startSpeed}>{ko ? '측정 시작' : 'Start Test'}</button>
      {/if}
    </div>
  {:else}
    <div class="etw-row">
      <span class="iface" title={hw?.network.active_interface ?? ''}>{hw?.network.active_interface || '—'}</span>
      <span class="etw" class:on={procs?.etw_active}>{procs?.etw_active ? 'ETW ON' : 'ETW OFF'}</span>
    </div>
    <div class="list">
      {#each (procs?.items ?? []).slice(0, 12) as p (p.pid)}
        <div class="row">
          <span class="name">{p.name}</span>
          <span class="val mono">
            {p.net_kbs >= 1024 ? `${(p.net_kbs / 1024).toFixed(1)} MB/s` : `${p.net_kbs.toFixed(0)} KB/s`}
          </span>
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .page { height: 100%; padding: 14px 12px 8px 12px; display: flex; flex-direction: column; gap: 6px; overflow: hidden; }
  .head { display: flex; flex-direction: column; gap: 2px; padding-right: 68px; }
  .title-row { display: flex; align-items: center; justify-content: space-between; }
  .title { font-size: 14px; font-weight: 700; color: #ffffff; }
  .sub { font-size: 10px; color: #a8a8b0; }
  .mini-btn { border: 1px solid #2d2d34; background: #202026; color: #d8d8df; border-radius: 4px; font-size: 10px; padding: 2px 7px; cursor: pointer; }
  .mini-btn.on { border-color: #f0f0f3; color: #ffffff; }
  .etw-row { display: flex; justify-content: space-between; align-items: center; gap: 6px; font-size: 10px; }
  .iface { color: #8b8b94; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .etw { font-size: 9px; padding: 1px 5px; border-radius: 4px; background: #202026; color: #8b8b94; flex-shrink: 0; }
  .etw.on { background: #16291e; color: #3ba55c; }
  .list { flex: 1; overflow-y: auto; display: flex; flex-direction: column; gap: 3px; }
  .row { height: 22px; background: #1a1a1e; border-radius: 4px; padding: 0 7px; display: flex; align-items: center; justify-content: space-between; gap: 6px; }
  .name { font-size: 11px; color: #f0f0f3; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .val { font-size: 10px; color: #00b0f4; font-weight: 700; flex-shrink: 0; }
  .speed-grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 6px; margin-top: 8px; }
  .scard { background: #1a1a1e; border: 1px solid #2d2d34; border-radius: 6px; padding: 12px 4px; display: flex; flex-direction: column; align-items: center; gap: 2px; }
  .slbl { font-size: 10px; color: #8b8b94; }
  .sval { font-size: 17px; font-weight: 700; color: #ffffff; }
  .sval.dl { color: #00b0f4; }
  .sval.ul { color: #3ba55c; }
  .sunit { font-size: 9px; color: #8b8b94; }
  .bar { height: 5px; border-radius: 3px; background: #2d2d34; overflow: hidden; margin-top: 4px; }
  .fill { height: 100%; background: #00b0f4; transition: width 0.2s; }
  .err { font-size: 10px; color: #ed4245; }
  .s-act { margin-top: auto; display: flex; }
  .act-btn { flex: 1; height: 28px; border: 1px solid #2d2d34; background: #202026; color: #ffffff; border-radius: 5px; font-size: 11px; font-weight: 700; cursor: pointer; }
  .act-btn.primary { border-color: #f0f0f3; }
  .act-btn.danger { background: #ed4245; border-color: #ed4245; }
  .mono { font-family: var(--font-mono); font-variant-numeric: tabular-nums; }
</style>
