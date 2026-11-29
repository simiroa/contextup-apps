<script>
  // Where results go, as one button beside the primary action (the Qt shell's OutputButton):
  // the menu picks a place, chooses a folder or opens the current one.
  import Icon from './Icon.svelte';

  /** @type {{ places: { key: string, label: string }[], place: string, customDir?: string,
   *   chooseLabel?: string, revealLabel?: string,
   *   onplace?: (key: string) => void, onchoose?: () => void, onreveal?: () => void }} */
  let { places, place, customDir = '', chooseLabel = 'Choose folder…', revealLabel = 'Open output folder', onplace, onchoose, onreveal } = $props();

  let open = $state(false);
  const folderName = (p) => p.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || p;
  const label = $derived(place === 'custom' && customDir ? folderName(customDir) : places.find((p) => p.key === place)?.label ?? '');

  /** @param {() => void} [fn] */
  function pick(fn) {
    open = false;
    fn?.();
  }
</script>

<svelte:window onclick={() => (open = false)} />

<div class="output">
  <button class="btn" title={place === 'custom' ? customDir : label} aria-haspopup="menu" aria-expanded={open}
    onclick={(e) => { e.stopPropagation(); open = !open; }}>
    <Icon name="folder" />
    <span class="label">{label}</span>
    <Icon name="chevron-down" size={14} />
  </button>
  {#if open}
    <div class="menu" role="menu">
      {#each places as p}
        <button role="menuitemradio" aria-checked={place === p.key} onclick={() => pick(() => onplace?.(p.key))}>
          <span class="mark">{#if place === p.key}<Icon name="check" size={14} />{/if}</span>{p.label}
        </button>
      {/each}
      {#if customDir}
        <button role="menuitemradio" aria-checked={place === 'custom'} title={customDir} onclick={() => pick(() => onplace?.('custom'))}>
          <span class="mark">{#if place === 'custom'}<Icon name="check" size={14} />{/if}</span>{folderName(customDir)}
        </button>
      {/if}
      <div class="sep"></div>
      <button role="menuitem" onclick={() => pick(onchoose)}><span class="mark"></span>{chooseLabel}</button>
      <button role="menuitem" onclick={() => pick(onreveal)}><span class="mark"><Icon name="folder-open" size={14} /></span>{revealLabel}</button>
    </div>
  {/if}
</div>

<style>
  .output {
    position: relative;
  }
  .btn {
    height: var(--control-height);
    max-width: 220px;
    padding: 0 12px;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    border-radius: var(--radius-field);
    border: 1px solid var(--border);
    background: var(--surface-subtle);
    cursor: pointer;
  }
  .btn:hover {
    background: var(--hover-bg);
  }
  .label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .menu {
    position: absolute;
    right: 0;
    bottom: calc(100% + 6px);
    min-width: 220px;
    padding: 4px;
    background: var(--surface-subtle);
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.45);
    z-index: 20;
  }
  .menu button {
    width: 100%;
    height: 32px;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 10px 0 6px;
    border: 0;
    border-radius: var(--radius-inner);
    background: transparent;
    text-align: left;
    cursor: pointer;
    white-space: nowrap;
  }
  .menu button:hover {
    background: var(--hover-bg);
  }
  .mark {
    width: 18px;
    display: inline-flex;
    justify-content: center;
    color: var(--accent-fore);
  }
  .sep {
    height: 1px;
    margin: 4px 0;
    background: var(--border);
  }
</style>
