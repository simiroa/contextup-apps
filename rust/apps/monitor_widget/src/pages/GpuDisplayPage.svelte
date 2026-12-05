<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import type { HardwareSnapshot, MonitorInfo } from '../types';

  let {
    hw,
    nightEnabled,
    nightKelvin,
    onNightChange,
    ko,
  }: {
    hw: HardwareSnapshot | null;
    nightEnabled: boolean;
    nightKelvin: number;
    onNightChange: (enabled: boolean, kelvin: number) => void;
    ko: boolean;
  } = $props();

  let monitors = $state<MonitorInfo[]>([]);
  let selIdx = $state(0);
  let err = $state('');

  let curMon = $derived(monitors[selIdx] ?? null);

  async function refreshMonitors() {
    try {
      monitors = await invoke<MonitorInfo[]>('get_monitors');
      if (selIdx >= monitors.length) selIdx = 0;
    } catch (e) {
      err = String(e);
    }
  }

  onMount(refreshMonitors);

  async function setBrightness(val: number) {
    if (!curMon) return;
    const dev = curMon.device_name;
    monitors = monitors.map((m) => (m.device_name === dev ? { ...m, brightness: val } : m));
    try {
      await invoke('set_monitor_brightness', { deviceName: dev, percent: val });
    } catch (e) {
      err = String(e);
    }
  }

  async function setHz(hz: number) {
    if (!curMon) return;
    const dev = curMon.device_name;
    err = '';
    try {
      await invoke('set_monitor_refresh', { deviceName: dev, hz });
      monitors = monitors.map((m) => (m.device_name === dev ? { ...m, current_hz: hz } : m));
    } catch (e) {
      err = String(e);
    }
  }

  async function toggleHdr() {
    if (!curMon || !curMon.hdr_supported) return;
    const dev = curMon.device_name;
    const next = !curMon.hdr_enabled;
    err = '';
    try {
      await invoke('set_monitor_hdr', { deviceName: dev, enable: next });
      monitors = monitors.map((m) => (m.device_name === dev ? { ...m, hdr_enabled: next } : m));
    } catch (e) {
      err = String(e);
    }
  }

  async function restoreAll() {
    err = '';
    try {
      monitors = await invoke<MonitorInfo[]>('restore_display_defaults');
      onNightChange(false, nightKelvin);
    } catch (e) {
      err = String(e);
    }
  }
</script>

<div class="page">
  <div class="head">
    <div class="title-row">
      <span class="title">GPU Monitor</span>
      <button class="mini-btn" onclick={() => invoke('open_path', { target: 'ms-settings:display' })}>
        Display Set.
      </button>
    </div>
    <div class="sub" title={hw?.gpu.name ?? ''}>{hw?.gpu.name || '—'}</div>
  </div>

  <!-- GPU Metrics Strip -->
  {#if hw?.gpu.available}
    <div class="chips">
      <span class="chip">Load <b>{hw.gpu.load_percent !== null ? `${Math.round(hw.gpu.load_percent)}%` : '—'}</b></span>
      {#if hw.gpu.temp_c !== null}<span class="chip">{Math.round(hw.gpu.temp_c)}°C</span>{/if}
      {#if hw.gpu.power_w !== null}<span class="chip">{Math.round(hw.gpu.power_w)}W</span>{/if}
      {#if hw.gpu.clock_mhz !== null}<span class="chip">{hw.gpu.clock_mhz}MHz</span>{/if}
      {#if hw.gpu.fan_percent !== null}<span class="chip">Fan {hw.gpu.fan_percent}%</span>{/if}
    </div>
  {/if}

  {#if err}<div class="err">{err}</div>{/if}

  <!-- Display Controls -->
  <div class="panel">
    {#if monitors.length > 1}
      <div class="mon-tabs">
        {#each monitors as m, i}
          <button class="mtab" class:active={selIdx === i} onclick={() => (selIdx = i)}>
            {i + 1}: {m.friendly_name.slice(0, 14)}
          </button>
        {/each}
      </div>
    {/if}

    {#if curMon}
      <!-- Brightness -->
      <div class="ctrl">
        <div class="c-row">
          <span>{ko ? '밝기' : 'Brightness'}</span>
          <span class="mono">{curMon.ddc_supported && curMon.brightness !== null ? `${curMon.brightness}%` : 'N/A'}</span>
        </div>
        {#if curMon.ddc_supported && curMon.brightness !== null}
          <input
            type="range"
            min="0"
            max="100"
            value={curMon.brightness}
            onchange={(e) => setBrightness(Number((e.target as HTMLInputElement).value))}
          />
        {/if}
      </div>

      <!-- Refresh Rate + HDR -->
      <div class="c-row">
        <span>{ko ? '주사율' : 'Refresh'}</span>
        <div class="inline">
          <select class="sel" value={curMon.current_hz} onchange={(e) => setHz(Number((e.target as HTMLSelectElement).value))}>
            {#each curMon.available_hz as hz}
              <option value={hz}>{hz} Hz</option>
            {/each}
          </select>
          <button class="tbtn" class:on={curMon.hdr_enabled} disabled={!curMon.hdr_supported} onclick={toggleHdr}>
            HDR
          </button>
        </div>
      </div>
    {/if}

    <!-- Night Mode -->
    <div class="ctrl">
      <div class="c-row">
        <label class="chk">
          <input
            type="checkbox"
            checked={nightEnabled}
            onchange={(e) => onNightChange((e.target as HTMLInputElement).checked, nightKelvin)}
          />
          <span>{ko ? '나이트 모드' : 'Night Mode'}</span>
        </label>
        <span class="mono">{nightKelvin}K</span>
      </div>
      {#if nightEnabled}
        <input
          type="range"
          min="2700"
          max="6500"
          step="100"
          value={nightKelvin}
          oninput={(e) => onNightChange(true, Number((e.target as HTMLInputElement).value))}
        />
      {/if}
    </div>

    <!-- Bottom Display Actions -->
    <div class="btn-row">
      <button class="act-btn" onclick={restoreAll}>{ko ? '복원' : 'Restore'}</button>
      <button class="act-btn warn" onclick={() => invoke('monitor_power_off')}>{ko ? '모니터 끄기' : 'Monitor Off'}</button>
    </div>
  </div>
</div>

<style>
  .page { height: 100%; padding: 14px 12px 8px 12px; display: flex; flex-direction: column; gap: 6px; overflow: hidden; }
  .head { display: flex; flex-direction: column; gap: 2px; padding-right: 68px; }
  .title-row { display: flex; align-items: center; justify-content: space-between; gap: 4px; }
  .title { font-size: 14px; font-weight: 700; color: #ffffff; }
  .sub { font-size: 10px; color: #a8a8b0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .mini-btn { border: 1px solid #2d2d34; background: #202026; color: #d8d8df; border-radius: 4px; font-size: 9px; padding: 2px 6px; cursor: pointer; }
  .mini-btn:hover { border-color: #f0f0f3; color: #fff; }
  .chips { display: flex; flex-wrap: wrap; gap: 4px; }
  .chip { background: #202026; border: 1px solid #2d2d34; border-radius: 4px; padding: 2px 6px; font-size: 10px; font-family: var(--font-mono); color: #d8d8df; }
  .chip b { color: #ffffff; }
  .err { font-size: 10px; color: #ed4245; }
  .panel { flex: 1; min-height: 0; overflow-y: auto; background: #1a1a1e; border: 1px solid #2d2d34; border-radius: 6px; padding: 8px; display: flex; flex-direction: column; gap: 8px; }
  .mon-tabs { display: flex; gap: 4px; overflow-x: auto; }
  .mtab { border: 1px solid #2d2d34; background: #202026; color: #8b8b94; border-radius: 4px; font-size: 9px; padding: 2px 6px; cursor: pointer; white-space: nowrap; }
  .mtab.active { border-color: #f0f0f3; color: #ffffff; }
  .ctrl { display: flex; flex-direction: column; gap: 3px; }
  .c-row { display: flex; justify-content: space-between; align-items: center; font-size: 11px; color: #d8d8df; }
  .chk { display: flex; align-items: center; gap: 5px; cursor: pointer; }
  .inline { display: flex; gap: 4px; align-items: center; }
  .sel { background: #202026; color: #f0f0f3; border: 1px solid #2d2d34; border-radius: 4px; font-size: 10px; padding: 2px 6px; }
  .tbtn { border: 1px solid #2d2d34; background: #202026; color: #8b8b94; border-radius: 4px; font-size: 10px; font-weight: 700; padding: 2px 7px; cursor: pointer; }
  .tbtn.on { background: #32323a; border-color: #f0f0f3; color: #ffffff; }
  .tbtn:disabled { opacity: 0.35; cursor: default; }
  .mono { font-family: var(--font-mono); font-size: 10px; color: #a8a8b0; }
  input[type='range'] { width: 100%; accent-color: #f0f0f3; height: 14px; }
  .btn-row { display: flex; gap: 6px; margin-top: auto; }
  .act-btn { flex: 1; height: 24px; border: 1px solid #2d2d34; background: #202026; color: #f0f0f3; border-radius: 5px; font-size: 10px; font-weight: 600; cursor: pointer; }
  .act-btn:hover { background: #2d2d34; border-color: #f0f0f3; }
  .act-btn.warn:hover { border-color: #faa61a; color: #faa61a; }
</style>
