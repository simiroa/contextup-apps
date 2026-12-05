<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import type { CleanupCategory, CleanupResult, HardwareSnapshot } from '../types';
  import { formatBytes } from '../strings';

  let { hw, ko }: { hw: HardwareSnapshot | null; ko: boolean } = $props();

  let showCleanup = $state(false);
  let cats = $state<CleanupCategory[]>([]);
  let sel = $state<Record<string, boolean>>({});
  let scanning = $state(false);
  let cleaning = $state(false);
  let msg = $state('');

  const NAMES_KO: Record<string, string> = {
    user_temp: '사용자 임시 파일',
    win_temp: 'Windows 임시 파일',
    shader_cache: 'GPU 셰이더 캐시',
    crash_dumps: '크래시 덤프',
    win_logs: 'Windows 로그',
  };
  const NAMES_EN: Record<string, string> = {
    user_temp: 'User Temp',
    win_temp: 'Windows Temp',
    shader_cache: 'Shader Cache',
    crash_dumps: 'Crash Dumps',
    win_logs: 'Windows Logs',
  };

  let totalRead = $derived((hw?.disks ?? []).reduce((s, d) => s + d.read_mbs, 0));
  let totalWrite = $derived((hw?.disks ?? []).reduce((s, d) => s + d.write_mbs, 0));

  async function openCleanup() {
    showCleanup = !showCleanup;
    if (showCleanup && cats.length === 0) await scan();
  }

  async function scan() {
    scanning = true;
    msg = '';
    try {
      cats = await invoke<CleanupCategory[]>('scan_cleanup');
      const next: Record<string, boolean> = {};
      for (const c of cats) next[c.id] = sel[c.id] ?? c.bytes > 0;
      sel = next;
    } finally {
      scanning = false;
    }
  }

  async function cleanNow() {
    const ids = cats.filter((c) => sel[c.id]).map((c) => c.id);
    if (!ids.length) return;
    cleaning = true;
    try {
      const res = await invoke<CleanupResult>('run_cleanup', { ids });
      msg = ko
        ? `${formatBytes(res.freed_bytes)} 확보 (${res.deleted_files}개 삭제)`
        : `Freed ${formatBytes(res.freed_bytes)} (${res.deleted_files} files)`;
      await scan();
    } finally {
      cleaning = false;
    }
  }

  function barColor(pct: number): string {
    if (pct >= 90) return '#ed4245';
    if (pct >= 75) return '#faa61a';
    return '#3ba55c';
  }
</script>

<div class="page">
  <div class="head">
    <div class="title-row">
      <span class="title">{showCleanup ? (ko ? '정리 도구' : 'Cleanup') : 'Fixed Drives'}</span>
      <button class="mini-btn" class:on={showCleanup} onclick={openCleanup}>
        {showCleanup ? (ko ? '드라이브' : 'Drives') : (ko ? '정리' : 'Cleanup')}
      </button>
    </div>
    <div class="sub mono">
      {hw?.disks.length ?? 0} Disks · R {totalRead.toFixed(1)} · W {totalWrite.toFixed(1)} MB/s
    </div>
  </div>

  {#if showCleanup}
    {#if msg}<div class="ok">{msg}</div>{/if}
    <div class="list">
      {#if scanning && cats.length === 0}
        <div class="muted">{ko ? '스캔 중…' : 'Scanning…'}</div>
      {:else}
        {#each cats as c (c.id)}
          <label class="c-row">
            <div class="c-left">
              <input type="checkbox" bind:checked={sel[c.id]} />
              <span>{(ko ? NAMES_KO : NAMES_EN)[c.id] ?? c.id}</span>
            </div>
            <span class="mono sz">{formatBytes(c.bytes)}</span>
          </label>
        {/each}
      {/if}
    </div>
    <div class="btn-row">
      <button class="act-btn" disabled={scanning || cleaning} onclick={scan}>{ko ? '스캔' : 'Scan'}</button>
      <button class="act-btn primary" disabled={scanning || cleaning} onclick={cleanNow}>
        {cleaning ? '…' : (ko ? '선택 정리' : 'Clean')}
      </button>
    </div>
  {:else}
    <div class="list">
      {#each hw?.disks ?? [] as d (d.mount)}
        <div class="drv">
          <div class="d-top">
            <span class="d-name"><b>{d.mount}</b> {d.label}</span>
            <span class="mono d-io">R {d.read_mbs.toFixed(1)} W {d.write_mbs.toFixed(1)} · {Math.round(d.active_percent)}%</span>
          </div>
          <div class="bar"><div class="fill" style="width:{Math.min(100, d.usage_percent)}%; background:{barColor(d.usage_percent)}"></div></div>
          <div class="d-sub mono">
            <span>{d.fs}</span>
            <span>{d.used_gb.toFixed(0)} / {d.total_gb.toFixed(0)} GB ({Math.round(d.usage_percent)}%)</span>
          </div>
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
  .ok { font-size: 10px; color: #3ba55c; background: #16291e; padding: 4px 6px; border-radius: 4px; }
  .list { flex: 1; overflow-y: auto; display: flex; flex-direction: column; gap: 6px; }
  .drv { background: #1a1a1e; border: 1px solid #2d2d34; border-radius: 5px; padding: 6px 8px; display: flex; flex-direction: column; gap: 4px; }
  .d-top { display: flex; justify-content: space-between; gap: 4px; font-size: 11px; }
  .d-name { color: #f0f0f3; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .d-io { font-size: 9px; color: #a8a8b0; flex-shrink: 0; }
  .bar { height: 5px; border-radius: 3px; background: #2d2d34; overflow: hidden; }
  .fill { height: 100%; border-radius: 3px; }
  .d-sub { display: flex; justify-content: space-between; font-size: 9px; color: #8b8b94; }
  .c-row { display: flex; justify-content: space-between; align-items: center; background: #1a1a1e; border: 1px solid #2d2d34; border-radius: 5px; padding: 6px 8px; font-size: 11px; cursor: pointer; }
  .c-left { display: flex; align-items: center; gap: 6px; }
  .sz { color: #00b0f4; font-size: 10px; font-weight: 700; }
  .btn-row { display: flex; gap: 6px; }
  .act-btn { flex: 1; height: 26px; border: 1px solid #2d2d34; background: #202026; color: #f0f0f3; border-radius: 5px; font-size: 11px; cursor: pointer; }
  .act-btn.primary { border-color: #f0f0f3; font-weight: 700; }
  .mono { font-family: var(--font-mono); font-variant-numeric: tabular-nums; }
  .muted { text-align: center; padding: 20px; color: #8b8b94; font-size: 11px; }
</style>
