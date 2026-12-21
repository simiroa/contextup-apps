<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import type { HardwareSnapshot, InitPayload, ProcessListSnapshot } from './types';
  import SidebarTile from './components/SidebarTile.svelte';
  import WeatherPage from './pages/WeatherPage.svelte';
  import ProcessPage from './pages/ProcessPage.svelte';
  import GpuDisplayPage from './pages/GpuDisplayPage.svelte';
  import DiskCleanupPage from './pages/DiskCleanupPage.svelte';
  import NetSpeedPage from './pages/NetSpeedPage.svelte';
  import ServerPortsPage from './pages/ServerPortsPage.svelte';

  let lang = $state('ko');
  let ko = $derived(lang.toLowerCase().startsWith('ko'));

  let activeTab = $state('weather');
  let expanded = $state(true);
  let compact = $state(false);
  let alwaysOnTop = $state(true);
  let opacity = $state(0.96);
  let nightEnabled = $state(false);
  let nightKelvin = $state(4200);

  let hw = $state<HardwareSnapshot | null>(null);
  let procs = $state<ProcessListSnapshot | null>(null);

  let cpuHist = $state<number[]>([]);
  let ramHist = $state<number[]>([]);
  let gpuHist = $state<number[]>([]);
  let vramHist = $state<number[]>([]);
  let diskHist = $state<number[]>([]);
  let netHist = $state<number[]>([]);

  // Live clock
  let dateStr = $state('');
  let timeStr = $state('');
  let compactIdx = $state(0);

  function updateClock() {
    const now = new Date();
    const days = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
    const y = now.getFullYear();
    const m = String(now.getMonth() + 1).padStart(2, '0');
    const d = String(now.getDate()).padStart(2, '0');
    dateStr = `${y}.${m}.${d} (${days[now.getDay()]})`;
    timeStr = now.toTimeString().slice(0, 8);
  }

  function pushHist(arr: number[], val: number): number[] {
    const next = [...arr, val];
    return next.length > 30 ? next.slice(next.length - 30) : next;
  }

  function recordHw(snap: HardwareSnapshot) {
    hw = snap;
    cpuHist = pushHist(cpuHist, snap.cpu.usage_percent);
    ramHist = pushHist(ramHist, snap.ram.usage_percent);
    gpuHist = pushHist(gpuHist, snap.gpu.load_percent ?? 0);
    const vramPct =
      snap.gpu.vram_used_mb !== null && snap.gpu.vram_total_mb
        ? (snap.gpu.vram_used_mb / snap.gpu.vram_total_mb) * 100
        : 0;
    vramHist = pushHist(vramHist, vramPct);
    const diskIo = snap.disks.reduce((s, d) => s + d.read_mbs + d.write_mbs, 0);
    diskHist = pushHist(diskHist, Math.min(100, (diskIo / 200) * 100));
    const netIo = snap.network.down_mbs + snap.network.up_mbs;
    netHist = pushHist(netHist, Math.min(100, (netIo / 25) * 100));
  }

  onMount(() => {
    updateClock();
    const clockTimer = setInterval(updateClock, 1000);
    const compactTimer = setInterval(() => {
      if (compact) compactIdx = (compactIdx + 1) % 4;
    }, 2500);

    let unlistenHw: (() => void) | undefined;
    let unlistenProc: (() => void) | undefined;

    invoke<InitPayload>('get_init').then((init) => {
      lang = init.lang;
      const valid = new Set(['weather', 'cpu', 'ram', 'gpu', 'vram', 'disk', 'net', 'srv']);
      activeTab = valid.has(init.settings.active_tab) ? init.settings.active_tab : 'weather';
      expanded = init.settings.expanded;
      compact = init.settings.compact;
      alwaysOnTop = init.settings.always_on_top;
      opacity = init.settings.opacity;
      nightEnabled = init.settings.night_mode_enabled;
      nightKelvin = init.settings.night_mode_kelvin;
      if (init.hardware) recordHw(init.hardware);
    });

    listen<HardwareSnapshot>('hardware-update', (ev) => recordHw(ev.payload)).then(
      (fn) => (unlistenHw = fn)
    );
    listen<ProcessListSnapshot>('processes-update', (ev) => {
      procs = ev.payload;
    }).then((fn) => (unlistenProc = fn));

    return () => {
      clearInterval(clockTimer);
      clearInterval(compactTimer);
      unlistenHw?.();
      unlistenProc?.();
    };
  });

  function selectTile(tab: string) {
    if (compact) {
      compact = false;
      expanded = true;
      activeTab = tab;
      invoke('set_active_tab', { tab });
      invoke('set_window_layout', { expanded: true, compact: false });
      return;
    }
    if (expanded && activeTab === tab) {
      expanded = false;
      invoke('set_window_layout', { expanded: false, compact: false });
    } else {
      activeTab = tab;
      expanded = true;
      invoke('set_active_tab', { tab });
      invoke('set_window_layout', { expanded: true, compact: false });
    }
  }

  function toggleCompact() {
    compact = !compact;
    invoke('set_window_layout', { expanded, compact });
  }

  function toggleTop() {
    alwaysOnTop = !alwaysOnTop;
    invoke('set_always_on_top', { enabled: alwaysOnTop });
  }

  function onOpacity(e: Event) {
    opacity = Number((e.target as HTMLInputElement).value);
    invoke('set_opacity', { opacity, save: e.type === 'change' });
  }

  function onNightChange(enabled: boolean, kelvin: number) {
    nightEnabled = enabled;
    nightKelvin = kelvin;
    invoke('set_night_mode', { enabled, kelvin });
  }

  let vramPct = $derived(
    hw?.gpu.vram_used_mb !== null && hw?.gpu.vram_total_mb
      ? (hw.gpu.vram_used_mb / hw.gpu.vram_total_mb) * 100
      : 0
  );
  let totalDiskMb = $derived((hw?.disks ?? []).reduce((s, d) => s + d.read_mbs + d.write_mbs, 0));
  let totalNetMb = $derived((hw?.network.down_mbs ?? 0) + (hw?.network.up_mbs ?? 0));
  let diskVal = $derived(totalDiskMb >= 1 ? `${totalDiskMb.toFixed(0)} MB/s` : '0 MB/s');
  let netVal = $derived(totalNetMb >= 0.05 ? `${totalNetMb.toFixed(1)} MB/s` : '0 MB/s');
</script>

<div class="shell" class:compact>
  <!-- Left 120px Live Sidebar -->
  <aside class="sidebar">
    <!-- Top Row (Draggable) -->
    <div class="top-row" data-tauri-drag-region>
      <button class="top-btn" class:on={alwaysOnTop} title="Always on Top" onclick={toggleTop}>Top</button>
      <div class="top-spacer" data-tauri-drag-region></div>
      <button class="win-btn" title="Compact Mode" onclick={toggleCompact}>{compact ? '+' : '−'}</button>
      <button class="win-btn close" title="Close Widget" onclick={() => invoke('quit_app')}>✕</button>
    </div>

    {#if compact}
      <!-- Compact cycling single metric tile -->
      {#if compactIdx === 0}
        <SidebarTile label="CPU" value={`${Math.round(hw?.cpu.usage_percent ?? 0)}%`} percent={hw?.cpu.usage_percent ?? 0} history={cpuHist} onclick={toggleCompact} />
      {:else if compactIdx === 1}
        <SidebarTile label="RAM" value={`${Math.round(hw?.ram.usage_percent ?? 0)}%`} percent={hw?.ram.usage_percent ?? 0} history={ramHist} onclick={toggleCompact} />
      {:else if compactIdx === 2}
        <SidebarTile label="GPU" value={`${Math.round(hw?.gpu.load_percent ?? 0)}%`} percent={hw?.gpu.load_percent ?? 0} history={gpuHist} onclick={toggleCompact} />
      {:else}
        <SidebarTile label="NET" value={netVal} percent={Math.min(100, (totalNetMb / 25) * 100)} history={netHist} onclick={toggleCompact} />
      {/if}
    {:else}
      <!-- Clock Tile (Weather Dashboard) -->
      <button
        class="clock-tile"
        class:active={expanded && activeTab === 'weather'}
        onclick={() => selectTile('weather')}
      >
        <div class="c-date">{dateStr}</div>
        <div class="c-time">{timeStr}</div>
        {#if expanded && activeTab === 'weather'}
          <span class="indicator"></span>
        {/if}
      </button>

      <!-- 7 Live Metric Sparkline Tiles -->
      <SidebarTile
        label="CPU"
        value={`${Math.round(hw?.cpu.usage_percent ?? 0)}%`}
        percent={hw?.cpu.usage_percent ?? 0}
        history={cpuHist}
        active={expanded && activeTab === 'cpu'}
        onclick={() => selectTile('cpu')}
      />
      <SidebarTile
        label="RAM"
        value={`${Math.round(hw?.ram.usage_percent ?? 0)}%`}
        percent={hw?.ram.usage_percent ?? 0}
        history={ramHist}
        active={expanded && activeTab === 'ram'}
        onclick={() => selectTile('ram')}
      />
      <SidebarTile
        label="GPU"
        value={`${Math.round(hw?.gpu.load_percent ?? 0)}%`}
        percent={hw?.gpu.load_percent ?? 0}
        history={gpuHist}
        active={expanded && activeTab === 'gpu'}
        onclick={() => selectTile('gpu')}
      />
      <SidebarTile
        label="VRAM"
        value={`${Math.round(vramPct)}%`}
        percent={vramPct}
        history={vramHist}
        active={expanded && activeTab === 'vram'}
        onclick={() => selectTile('vram')}
      />
      <SidebarTile
        label="DISK"
        value={diskVal}
        percent={Math.min(100, (totalDiskMb / 200) * 100)}
        history={diskHist}
        active={expanded && activeTab === 'disk'}
        onclick={() => selectTile('disk')}
      />
      <SidebarTile
        label="NET"
        value={netVal}
        percent={Math.min(100, (totalNetMb / 25) * 100)}
        history={netHist}
        active={expanded && activeTab === 'net'}
        onclick={() => selectTile('net')}
      />
      <SidebarTile
        label="SRV"
        value={`${hw?.open_ports_count ?? 0} Port`}
        percent={Math.min(35, (hw?.open_ports_count ?? 0) * 1.5)}
        history={[20, 20]}
        active={expanded && activeTab === 'srv'}
        onclick={() => selectTile('srv')}
      />
    {/if}
  </aside>

  <!-- Right 280px Expanded Detail Pane -->
  {#if expanded && !compact}
    <main class="content">
      <!-- Floating mini opacity slider in top-right (just like original) -->
      <div class="opacity-wrap" title={`Opacity ${Math.round(opacity * 100)}%`}>
        <input
          class="opacity-slider"
          type="range"
          min="0.25"
          max="1"
          step="0.02"
          value={opacity}
          oninput={onOpacity}
          onchange={onOpacity}
        />
      </div>

      {#if activeTab === 'weather'}
        <WeatherPage {lang} />
      {:else if activeTab === 'cpu'}
        <ProcessPage mode="cpu" {hw} {procs} {ko} />
      {:else if activeTab === 'ram'}
        <ProcessPage mode="ram" {hw} {procs} {ko} />
      {:else if activeTab === 'gpu'}
        <GpuDisplayPage {hw} {nightEnabled} {nightKelvin} {onNightChange} {ko} />
      {:else if activeTab === 'vram'}
        <ProcessPage mode="vram" {hw} {procs} {ko} />
      {:else if activeTab === 'disk'}
        <DiskCleanupPage {hw} {ko} />
      {:else if activeTab === 'net'}
        <NetSpeedPage {hw} {procs} {ko} />
      {:else if activeTab === 'srv'}
        <ServerPortsPage {ko} />
      {/if}
    </main>
  {/if}
</div>

<style>
  :global(html, body) {
    background: #121214 !important;
    color: #f0f0f3;
  }
  .shell {
    width: 100vw;
    height: 100vh;
    display: flex;
    background: #121214;
    overflow: hidden;
  }
  .sidebar {
    width: 120px;
    flex-shrink: 0;
    height: 100%;
    background: #1a1a1e;
    padding: 5px 6px 6px 6px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .top-row {
    height: 24px;
    display: flex;
    align-items: center;
    padding: 0 2px;
    margin-bottom: 2px;
  }
  .top-spacer { flex: 1; height: 100%; }
  .top-btn {
    height: 22px;
    padding: 0 5px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: #8b8b94;
    font-size: 11px;
    font-weight: 700;
    cursor: pointer;
  }
  .top-btn:hover { color: #ffffff; background: #303036; }
  .top-btn.on { background: #27272b; color: #ffffff; }
  .win-btn {
    width: 22px;
    height: 22px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: #8b8b94;
    font-size: 13px;
    line-height: 1;
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
  }
  .win-btn:hover { color: #ffffff; background: #303036; }
  .win-btn.close:hover { color: #ed4245; background: transparent; }

  .clock-tile {
    position: relative;
    width: 100%;
    height: 36px;
    border: none;
    border-radius: 4px;
    background: transparent;
    padding: 2px 6px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    margin-bottom: 2px;
  }
  .clock-tile:hover { background: rgba(255, 255, 255, 0.04); }
  .clock-tile.active { background: rgba(255, 255, 255, 0.05); }
  .c-date { font-size: 9.5px; color: #a8a8b0; line-height: 1.1; }
  .c-time {
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    font-size: 15px;
    font-weight: 700;
    color: #ffffff;
    line-height: 1.2;
  }
  .indicator {
    position: absolute;
    right: 0;
    top: 4px;
    bottom: 4px;
    width: 3px;
    border-radius: 2px;
    background: #f0f0f3;
  }

  .content {
    position: relative;
    flex: 1;
    min-width: 0;
    height: 100%;
    background: #121214;
    overflow: hidden;
  }
  .opacity-wrap {
    position: absolute;
    top: 8px;
    right: 12px;
    z-index: 10;
    display: flex;
    align-items: center;
  }
  .opacity-slider {
    -webkit-appearance: none;
    appearance: none;
    width: 58px;
    height: 2px;
    background: #2d2d34;
    border-radius: 1px;
    outline: none;
    cursor: pointer;
  }
  .opacity-slider::-webkit-slider-thumb {
    -webkit-appearance: none;
    appearance: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: #8b8b94;
    cursor: pointer;
  }
  .opacity-slider::-webkit-slider-thumb:hover {
    background: #f0f0f3;
  }
</style>
