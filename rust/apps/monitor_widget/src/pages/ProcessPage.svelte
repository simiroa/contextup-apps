<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import type { HardwareSnapshot, ProcessItem, ProcessListSnapshot } from '../types';

  let {
    mode,
    hw,
    procs,
    ko,
  }: {
    mode: 'cpu' | 'ram' | 'vram';
    hw: HardwareSnapshot | null;
    procs: ProcessListSnapshot | null;
    ko: boolean;
  } = $props();

  let pending = $state<{ proc: ProcessItem; action: 'kill' | 'suspend' | 'resume' } | null>(null);
  let err = $state('');

  let title = $derived(mode === 'cpu' ? 'CPU Usage' : mode === 'ram' ? 'RAM Usage' : 'VRAM Usage');

  let subtitle = $derived.by(() => {
    if (!hw) return '—';
    if (mode === 'cpu') {
      const bits = [`${hw.cpu.physical_cores}C/${hw.cpu.logical_cores}T`, `${(hw.cpu.frequency_mhz / 1000).toFixed(2)}GHz`];
      if (hw.cpu.temp_c !== null) bits.push(`${Math.round(hw.cpu.temp_c)}°C`);
      if (hw.cpu.power_w !== null) bits.push(`${Math.round(hw.cpu.power_w)}W`);
      return bits.join(' · ');
    }
    if (mode === 'ram') {
      const spd = hw.ram.speed_mhz ? ` · ${hw.ram.speed_mhz}MHz` : '';
      return `${hw.ram.used_gb.toFixed(1)} / ${hw.ram.total_gb.toFixed(1)} GB${spd}`;
    }
    if (hw.gpu.vram_used_mb !== null && hw.gpu.vram_total_mb !== null) {
      return `${(hw.gpu.vram_used_mb / 1024).toFixed(1)} / ${(hw.gpu.vram_total_mb / 1024).toFixed(1)} GB`;
    }
    return hw.gpu.name || '—';
  });

  let headlinePct = $derived.by(() => {
    if (!hw) return '—';
    if (mode === 'cpu') return `${Math.round(hw.cpu.usage_percent)}%`;
    if (mode === 'ram') return `${Math.round(hw.ram.usage_percent)}%`;
    if (hw.gpu.vram_used_mb !== null && hw.gpu.vram_total_mb) {
      return `${Math.round((hw.gpu.vram_used_mb / hw.gpu.vram_total_mb) * 100)}%`;
    }
    return '—';
  });

  function metricText(p: ProcessItem): string {
    if (mode === 'cpu') return `${p.cpu_percent.toFixed(1)}%`;
    if (mode === 'ram') return p.ram_mb >= 1024 ? `${(p.ram_mb / 1024).toFixed(1)}G` : `${Math.round(p.ram_mb)}M`;
    return p.vram_mb >= 1 ? `${Math.round(p.vram_mb)}M` : `${p.gpu_percent.toFixed(0)}%`;
  }

  function barPct(p: ProcessItem): number {
    if (mode === 'cpu') return Math.min(100, p.cpu_percent);
    if (mode === 'ram') return hw?.ram.total_gb ? Math.min(100, (p.ram_mb / (hw.ram.total_gb * 1024)) * 100) : 0;
    return hw?.gpu.vram_total_mb ? Math.min(100, (p.vram_mb / hw.gpu.vram_total_mb) * 100) : Math.min(100, p.gpu_percent);
  }

  function barColor(pct: number): string {
    if (pct >= 70) return '#ed4245';
    if (pct >= 40) return '#faa61a';
    if (pct >= 20) return '#fee75c';
    return '#3ba55c';
  }

  async function confirmRun() {
    if (!pending) return;
    const { proc, action } = pending;
    pending = null;
    err = '';
    try {
      await invoke('process_action', { pid: proc.pid, action });
    } catch (e) {
      err = String(e);
    }
  }
</script>

<div class="page">
  <div class="head">
    <div class="title-row">
      <span class="title">{title}</span>
      <span class="pct">{headlinePct}</span>
    </div>
    <div class="sub">{subtitle}</div>
  </div>

  {#if err}<div class="err">{err}</div>{/if}

  {#if pending}
    <div class="confirm-box">
      <div class="c-msg">
        <b>{pending.proc.name}</b> (PID {pending.proc.pid})<br />
        {pending.action === 'kill'
          ? ko ? '강제 종료할까요?' : 'Terminate process?'
          : pending.action === 'suspend'
          ? ko ? '일시 중지할까요?' : 'Suspend process?'
          : ko ? '재개할까요?' : 'Resume process?'}
      </div>
      <div class="c-btns">
        <button class="c-btn" onclick={() => (pending = null)}>{ko ? '취소' : 'Cancel'}</button>
        <button class="c-btn" class:danger={pending.action === 'kill'} onclick={confirmRun}>
          {ko ? '확인' : 'Confirm'}
        </button>
      </div>
    </div>
  {/if}

  <div class="list">
    {#each (procs?.items ?? []).slice(0, 12) as p (p.pid)}
      {@const pct = barPct(p)}
      <div class="row" title={`${p.name} (PID ${p.pid})`}>
        <div class="bg-bar" style="width:{pct}%; background:{barColor(pct)}"></div>
        <span class="name">{p.name}</span>
        <span class="val">{metricText(p)}</span>
        <div class="acts">
          <button class="a" title="Suspend" onclick={() => (pending = { proc: p, action: 'suspend' })}>⏸</button>
          <button class="a" title="Resume" onclick={() => (pending = { proc: p, action: 'resume' })}>▶</button>
          <button class="a del" title="Kill" onclick={() => (pending = { proc: p, action: 'kill' })}>✕</button>
        </div>
      </div>
    {/each}
  </div>
</div>

<style>
  .page { height: 100%; padding: 14px 12px 8px 12px; display: flex; flex-direction: column; gap: 6px; overflow: hidden; }
  .head { display: flex; flex-direction: column; gap: 2px; padding-right: 68px; }
  .title-row { display: flex; align-items: baseline; justify-content: space-between; gap: 6px; }
  .title { font-size: 14px; font-weight: 700; color: #ffffff; }
  .pct { font-size: 13px; font-weight: 700; color: #f0f0f3; font-family: var(--font-mono); }
  .sub { font-size: 10px; color: #a8a8b0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .err { font-size: 10px; color: #ed4245; background: #2a1818; padding: 4px 6px; border-radius: 4px; }
  .confirm-box { background: #202026; border: 1px solid #2d2d34; border-radius: 6px; padding: 8px; display: flex; flex-direction: column; gap: 6px; }
  .c-msg { font-size: 11px; color: #f0f0f3; }
  .c-btns { display: flex; justify-content: flex-end; gap: 6px; }
  .c-btn { border: 1px solid #2d2d34; background: #1a1a1e; color: #f0f0f3; border-radius: 4px; padding: 2px 8px; font-size: 10px; cursor: pointer; }
  .c-btn.danger { background: #ed4245; border-color: #ed4245; color: #fff; }
  .list { flex: 1; overflow-y: auto; display: flex; flex-direction: column; gap: 3px; }
  .row {
    position: relative;
    height: 24px;
    border-radius: 4px;
    background: #1a1a1e;
    padding: 0 6px;
    display: flex;
    align-items: center;
    gap: 6px;
    overflow: hidden;
  }
  .bg-bar { position: absolute; left: 0; top: 0; bottom: 0; opacity: 0.16; pointer-events: none; }
  .name { position: relative; flex: 1; font-size: 11px; color: #f0f0f3; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .val { position: relative; font-family: var(--font-mono); font-size: 10px; font-weight: 700; color: #d8d8df; flex-shrink: 0; }
  .acts { position: relative; display: flex; gap: 2px; opacity: 0.25; transition: opacity 0.15s; }
  .row:hover .acts { opacity: 1; }
  .a { width: 17px; height: 17px; border: none; border-radius: 3px; background: #2d2d34; color: #f0f0f3; font-size: 9px; cursor: pointer; padding: 0; }
  .a.del:hover { background: #ed4245; color: #fff; }
</style>
