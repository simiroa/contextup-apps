<script>
  // A context menu at a point (right-click, or under a "⋯" button). It stays inside the window,
  // closes on Escape or a click elsewhere, and works with the arrow keys.

  /** @typedef {{ label?: string, onselect?: () => void, disabled?: boolean, danger?: boolean, separator?: boolean }} Item */
  /** @type {{ x: number, y: number, items: Item[], onclose: () => void, label?: string }} */
  let { x, y, items, onclose, label = 'Menu' } = $props();

  let menu = $state(/** @type {HTMLElement | null} */ (null));
  let left = $state(0);
  let top = $state(0);

  $effect(() => {
    if (!menu) return;
    const { offsetWidth, offsetHeight } = menu;
    left = Math.max(4, Math.min(x, window.innerWidth - offsetWidth - 4));
    top = Math.max(4, y + offsetHeight > window.innerHeight - 4 ? y - offsetHeight : y);
  });

  /** @param {HTMLElement} node */
  function focusMenu(node) {
    node.focus();
  }

  const enabled = () => /** @type {HTMLButtonElement[]} */ ([...(menu?.querySelectorAll('button:not([disabled])') ?? [])]);

  /** @param {KeyboardEvent} e */
  function onkey(e) {
    if (e.key === 'Escape' || e.key === 'Tab') {
      e.preventDefault();
      onclose();
      return;
    }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const buttons = enabled();
    const at = buttons.indexOf(/** @type {HTMLButtonElement} */ (document.activeElement));
    const step = e.key === 'ArrowDown' ? 1 : -1;
    const next = at < 0 ? (step > 0 ? 0 : buttons.length - 1) : (at + step + buttons.length) % buttons.length;
    buttons[next]?.focus();
  }

  /** @param {Item} item */
  function pick(item) {
    onclose();
    item.onselect?.();
  }
</script>

<svelte:window
  onpointerdown={(e) => menu && !menu.contains(/** @type {Node} */ (e.target)) && onclose()}
  onblur={onclose}
  onresize={onclose}
/>

<div class="menu" role="menu" aria-label={label} tabindex="-1" style:left="{left}px" style:top="{top}px" bind:this={menu} use:focusMenu onkeydown={onkey}>
  {#each items as item}
    {#if item.separator}
      <div class="sep" role="separator"></div>
    {:else}
      <button role="menuitem" class:danger={item.danger} disabled={item.disabled} onclick={() => pick(item)}>{item.label}</button>
    {/if}
  {/each}
</div>

<style>
  .menu {
    position: fixed;
    min-width: 190px;
    max-width: 320px;
    padding: 4px;
    background: var(--surface-subtle);
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.45);
    z-index: 45;
    outline: none;
  }
  button {
    width: 100%;
    height: 32px;
    display: block;
    padding: 0 12px;
    border: 0;
    border-radius: var(--radius-inner);
    background: transparent;
    text-align: left;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    cursor: pointer;
  }
  button:hover:not(:disabled),
  button:focus-visible {
    background: var(--hover-bg);
    outline: none;
  }
  button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .danger {
    color: var(--error-fore);
  }
  .sep {
    height: 1px;
    margin: 4px 0;
    background: var(--border);
  }
</style>
