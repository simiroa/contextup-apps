<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import type { GeoCandidate, WeatherSnapshot } from '../types';
  import { wmoIcon, wmoLabel } from '../strings';

  let { lang }: { lang: string } = $props();
  let ko = $derived(lang.toLowerCase().startsWith('ko'));

  let weather = $state<WeatherSnapshot | null>(null);
  let loading = $state(false);
  let error = $state('');
  let subTab = $state<'hourly' | 'weekly'>('hourly');

  let showPicker = $state(false);
  let query = $state('');
  let results = $state<GeoCandidate[]>([]);

  async function load(forceAuto = false) {
    loading = true;
    error = '';
    try {
      weather = await invoke<WeatherSnapshot>('get_weather', { forceAuto });
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  onMount(() => load(false));

  async function doSearch() {
    if (!query.trim()) return;
    try {
      results = await invoke<GeoCandidate[]>('search_weather_cities', { query });
    } catch (e) {
      error = String(e);
    }
  }

  async function selectCity(c: GeoCandidate) {
    showPicker = false;
    query = '';
    results = [];
    loading = true;
    try {
      weather = await invoke<WeatherSnapshot>('set_weather_location', {
        location: { name: c.name, lat: c.lat, lon: c.lon, manual: true },
      });
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  // Build smooth hourly curve SVG points (8 samples, every 1h)
  let hourlyGraph = $derived.by(() => {
    const pts = (weather?.hourly ?? []).slice(0, 8);
    if (pts.length < 2) return null;
    const temps = pts.map((p) => p.temp_c);
    const minT = Math.min(...temps);
    const maxT = Math.max(...temps);
    const span = Math.max(2, maxT - minT);

    const w = 248;
    const padX = 14;
    const topY = 24;
    const botY = 66;
    const step = (w - padX * 2) / (pts.length - 1);

    const coords = pts.map((p, i) => {
      const x = padX + i * step;
      const y = botY - ((p.temp_c - minT) / span) * (botY - topY);
      return { x, y, temp: Math.round(p.temp_c), hour: `${p.time.slice(11, 13)}h`, showHour: i % 2 === 0 };
    });

    // Smooth cubic bezier path
    let d = `M ${coords[0].x.toFixed(1)} ${coords[0].y.toFixed(1)}`;
    for (let i = 0; i < coords.length - 1; i++) {
      const p0 = coords[i];
      const p1 = coords[i + 1];
      const cx = ((p0.x + p1.x) / 2).toFixed(1);
      d += ` C ${cx} ${p0.y.toFixed(1)}, ${cx} ${p1.y.toFixed(1)}, ${p1.x.toFixed(1)} ${p1.y.toFixed(1)}`;
    }
    const areaD = `${d} L ${coords[coords.length - 1].x.toFixed(1)} 78 L ${coords[0].x.toFixed(1)} 78 Z`;
    return { coords, d, areaD };
  });

  let dustDisplay = $derived.by(() => {
    if (!weather) return { text: '-', color: '#a8a8b0' };
    const p = weather.pm10 ?? weather.pm2_5;
    if (p === null) return { text: '-', color: '#a8a8b0' };
    const val = `${Math.round(p)}`;
    if (p <= 30) return { text: val, color: '#3ba55c' };
    if (p <= 80) return { text: val, color: '#00b0f4' };
    if (p <= 150) return { text: val, color: '#faa61a' };
    return { text: val, color: '#ed4245' };
  });

  let curPrecip = $derived(weather?.hourly?.[0]?.precip_prob ?? 0);
</script>

<div class="page">
  <!-- City button top-left -->
  <div class="loc-row">
    <button class="loc-btn" onclick={() => (showPicker = !showPicker)}>
      {weather?.location.name ?? (ko ? '위치 확인 중…' : 'Locating…')}
    </button>
    {#if showPicker}
      <button class="mini-act" onclick={() => { showPicker = false; load(true); }}>
        {ko ? '자동' : 'Auto'}
      </button>
    {/if}
  </div>

  {#if showPicker}
    <div class="picker">
      <div class="p-row">
        <input
          class="p-input"
          type="text"
          bind:value={query}
          placeholder={ko ? '도시 검색 (서울, Busan…)' : 'Search city…'}
          onkeydown={(e) => e.key === 'Enter' && doSearch()}
        />
        <button class="p-btn" onclick={doSearch}>{ko ? '검색' : 'Go'}</button>
      </div>
      {#if results.length > 0}
        <div class="p-list">
          {#each results as c}
            <button class="p-item" onclick={() => selectCity(c)}>
              <b>{c.name}</b> <span>{[c.admin1, c.country].filter(Boolean).join(', ')}</span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {:else if error}
    <div class="center-msg err">{error}</div>
  {:else if loading && !weather}
    <div class="center-msg">{ko ? '날씨 불러오는 중…' : 'Loading weather…'}</div>
  {:else if weather}
    <!-- Hero Row: Icon + Huge Temp + Alert -->
    <div class="hero">
      <div class="hero-left">
        <span class="wx-ico">{wmoIcon(weather.weather_code)}</span>
        <div class="temp-col">
          <div class="temp">{Math.round(weather.temp_c)}°</div>
          <div class="cond">{wmoLabel(weather.weather_code, ko)}</div>
        </div>
      </div>

      {#if weather.alerts.length > 0}
        {@const a = weather.alerts[0]}
        <div class="alert-box" class:danger={a.level === 'danger'}>
          <span class="alert-ico">{a.level === 'danger' ? '❄' : '⚠'}</span>
          <span class="alert-lbl">{a.title}</span>
        </div>
      {/if}
    </div>

    <!-- 4-column stat strip -->
    <div class="stats">
      <div class="st">
        <span class="st-ico" style="color:#3ba55c">↕</span>
        <span class="st-val">{weather.wind_ms.toFixed(1)} m/s</span>
        <span class="st-lbl">{ko ? '바람' : 'Wind'}</span>
      </div>
      <div class="st">
        <span class="st-ico" style="color:#3ba55c">💧</span>
        <span class="st-val">{weather.humidity}%</span>
        <span class="st-lbl">{ko ? '습도' : 'Humid'}</span>
      </div>
      <div class="st">
        <span class="st-ico" style="color:#a8a8b0">☂</span>
        <span class="st-val">{curPrecip}%</span>
        <span class="st-lbl">{ko ? '강수' : 'Precip'}</span>
      </div>
      <div class="st">
        <span class="st-ico" style="color:{dustDisplay.color}">●</span>
        <span class="st-val" style="color:{dustDisplay.color}">{dustDisplay.text}</span>
        <span class="st-lbl">{ko ? '미세' : 'Dust'}</span>
      </div>
    </div>

    <!-- Centered Hourly / Weekly Tabs -->
    <div class="sub-tabs">
      <button class="stab" class:active={subTab === 'hourly'} onclick={() => (subTab = 'hourly')}>
        Hourly
      </button>
      <button class="stab" class:active={subTab === 'weekly'} onclick={() => (subTab = 'weekly')}>
        Weekly
      </button>
    </div>

    <!-- Bottom Content -->
    {#if subTab === 'hourly' && hourlyGraph}
      <svg class="hourly-svg" viewBox="0 0 248 96">
        <defs>
          <linearGradient id="tempGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#f5c518" stop-opacity="0.32" />
            <stop offset="100%" stop-color="#f5c518" stop-opacity="0.0" />
          </linearGradient>
        </defs>
        <path d={hourlyGraph.areaD} fill="url(#tempGrad)" />
        <path d={hourlyGraph.d} fill="none" stroke="#f5c518" stroke-width="2" stroke-linecap="round" />
        {#each hourlyGraph.coords as pt}
          <circle cx={pt.x} cy={pt.y} r="2.6" fill="#f5c518" />
          <text x={pt.x} y={pt.y - 8} text-anchor="middle" fill="#e6e6eb" font-size="10" font-weight="600">
            {pt.temp}°
          </text>
          {#if pt.showHour}
            <text x={pt.x} y="92" text-anchor="middle" fill="#8b8b94" font-size="9.5">
              {pt.hour}
            </text>
          {/if}
        {/each}
      </svg>
    {:else}
      <div class="weekly">
        {#each weather.daily as d}
          <div class="w-row">
            <span class="w-date">{d.date.slice(5)}</span>
            <span class="w-ico">{wmoIcon(d.weather_code)}</span>
            <span class="w-pop">{d.precip_prob_max > 0 ? `${d.precip_prob_max}%` : ''}</span>
            <span class="w-rng">{Math.round(d.temp_min)}° / <b>{Math.round(d.temp_max)}°</b></span>
          </div>
        {/each}
      </div>
    {/if}
  {/if}
</div>

<style>
  .page {
    height: 100%;
    padding: 16px 14px 8px 14px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    overflow: hidden;
  }
  .loc-row { display: flex; align-items: center; gap: 6px; }
  .loc-btn {
    border: none;
    background: transparent;
    color: #f0f0f3;
    font-size: 13px;
    font-weight: 700;
    padding: 0;
    cursor: pointer;
  }
  .loc-btn:hover { color: #ffffff; text-decoration: underline; }
  .mini-act {
    border: 1px solid #2d2d34;
    background: #202026;
    color: #a8a8b0;
    border-radius: 4px;
    font-size: 10px;
    padding: 1px 6px;
    cursor: pointer;
  }
  .picker { display: flex; flex-direction: column; gap: 6px; flex: 1; min-height: 0; }
  .p-row { display: flex; gap: 4px; }
  .p-input {
    flex: 1; height: 26px; background: #202026; border: 1px solid #2d2d34;
    border-radius: 4px; padding: 0 8px; font-size: 11px; color: #f0f0f3;
  }
  .p-btn {
    height: 26px; padding: 0 10px; background: #2d2d34; border: none;
    border-radius: 4px; color: #ffffff; font-size: 11px; cursor: pointer;
  }
  .p-list { flex: 1; overflow-y: auto; display: flex; flex-direction: column; gap: 2px; }
  .p-item {
    text-align: left; border: none; background: transparent; color: #f0f0f3;
    padding: 5px 6px; border-radius: 4px; font-size: 11px; cursor: pointer;
  }
  .p-item:hover { background: #202026; }
  .p-item span { color: #8b8b94; font-size: 10px; margin-left: 4px; }
  .center-msg { flex: 1; display: flex; align-items: center; justify-content: center; color: #8b8b94; font-size: 11px; }
  .center-msg.err { color: #ed4245; }
  .hero { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .hero-left { display: flex; align-items: center; gap: 10px; }
  .wx-ico { font-size: 38px; line-height: 1; }
  .temp-col { display: flex; flex-direction: column; }
  .temp { font-size: 32px; font-weight: 700; line-height: 1.05; color: #ffffff; }
  .cond { font-size: 12px; font-weight: 600; color: #f5c518; }
  .alert-box {
    display: flex; flex-direction: column; align-items: center; gap: 2px;
    color: #00d2ff; text-align: center; max-width: 96px;
  }
  .alert-box.danger { color: #00d2ff; }
  .alert-ico { font-size: 24px; line-height: 1; }
  .alert-lbl { font-size: 10px; font-weight: 700; line-height: 1.2; }
  .stats {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 4px;
    margin-top: 2px;
  }
  .st { display: flex; flex-direction: column; align-items: center; gap: 1px; }
  .st-ico { font-size: 11px; line-height: 1; }
  .st-val { font-size: 11px; font-weight: 700; color: #f0f0f3; font-family: var(--font-mono); }
  .st-lbl { font-size: 9px; color: #8b8b94; }
  .sub-tabs { display: flex; justify-content: center; gap: 14px; margin-top: 2px; }
  .stab {
    border: none;
    background: transparent;
    color: #8b8b94;
    font-size: 11px;
    font-weight: 700;
    padding: 2px 2px 4px 2px;
    border-bottom: 2px solid transparent;
    cursor: pointer;
  }
  .stab.active { color: #ffffff; border-bottom-color: #f0f0f3; }
  .hourly-svg { width: 100%; height: 98px; margin-top: auto; }
  .weekly { flex: 1; overflow-y: auto; display: flex; flex-direction: column; gap: 4px; }
  .w-row {
    display: grid;
    grid-template-columns: 40px 24px 34px 1fr;
    align-items: center;
    font-size: 11px;
    padding: 2px 4px;
    border-radius: 4px;
  }
  .w-row:hover { background: #202026; }
  .w-date { color: #a8a8b0; font-family: var(--font-mono); font-size: 10px; }
  .w-pop { color: #00b0f4; font-size: 10px; font-family: var(--font-mono); }
  .w-rng { text-align: right; color: #8b8b94; font-family: var(--font-mono); font-size: 10px; }
  .w-rng b { color: #f0f0f3; }
</style>
