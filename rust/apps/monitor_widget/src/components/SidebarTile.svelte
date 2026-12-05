<script lang="ts">
  let {
    label,
    value,
    percent = 0,
    history = [],
    active = false,
    onclick,
  }: {
    label: string;
    value: string;
    percent?: number;
    history?: number[];
    active?: boolean;
    onclick: () => void;
  } = $props();

  let color = $derived.by(() => {
    if (percent >= 90) return '#ed4245';
    if (percent >= 70) return '#faa61a';
    if (percent >= 40) return '#fee75c';
    return '#3ba55c';
  });

  let fillWidth = $derived(Math.max(0, Math.min(100, percent)));

  let paths = $derived.by(() => {
    const w = 108;
    const h = 30;
    const sparkH = 14;
    if (history.length < 2) {
      return {
        line: `0,${h - 1} ${w},${h - 1}`,
        area: `0,${h} 0,${h - 1} ${w},${h - 1} ${w},${h}`,
      };
    }
    const step = w / (history.length - 1);
    const pts = history.map((v, i) => {
      const clamped = Math.max(0, Math.min(100, v));
      const y = h - 1 - (clamped / 100) * sparkH;
      return `${(i * step).toFixed(1)},${y.toFixed(1)}`;
    });
    return {
      line: pts.join(' '),
      area: `0,${h} ${pts.join(' ')} ${w},${h}`,
    };
  });
</script>

<button class="tile" class:active {onclick}>
  <!-- Horizontal subtle progress wash -->
  <div class="wash" style="width:{fillWidth}%; background:{color}"></div>

  <!-- Bottom sparkline -->
  <svg class="spark" viewBox="0 0 108 30" preserveAspectRatio="none">
    <polygon points={paths.area} fill={color} fill-opacity="0.16" />
    <polyline points={paths.line} fill="none" stroke={color} stroke-width="1.3" />
  </svg>

  <!-- Label + Value -->
  <div class="row">
    <span class="lbl" style="color:{color}">{label}</span>
    <span class="val" style="color:{color}">{value}</span>
  </div>

  {#if active}
    <span class="indicator"></span>
  {/if}
</button>

<style>
  .tile {
    position: relative;
    width: 100%;
    height: 32px;
    border: none;
    border-radius: 4px;
    background: transparent;
    padding: 0 8px 4px 8px;
    cursor: pointer;
    overflow: hidden;
    display: flex;
    align-items: center;
    text-align: left;
  }
  .tile:hover {
    background: rgba(255, 255, 255, 0.04);
  }
  .tile.active {
    background: rgba(255, 255, 255, 0.06);
  }
  .wash {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    opacity: 0.14;
    pointer-events: none;
    transition: width 0.25s ease;
  }
  .spark {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
  }
  .row {
    position: relative;
    z-index: 1;
    width: 100%;
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 4px;
  }
  .lbl {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.02em;
  }
  .val {
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    font-size: 11px;
    font-weight: 700;
    white-space: nowrap;
  }
  .indicator {
    position: absolute;
    right: 0;
    top: 4px;
    bottom: 4px;
    width: 3px;
    border-radius: 2px;
    background: #f0f0f3;
    z-index: 2;
  }
</style>
