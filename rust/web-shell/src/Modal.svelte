<script>
  // A dialog over the window (the Qt shell's framed dialog): title with a close button, the body,
  // and a bottom row for the actions. Escape closes; focus stays inside while it is open.
  import Icon from './Icon.svelte';

  /** @type {{ title: string, onclose: () => void, width?: number, closeLabel?: string, children?: any, actions?: any }} */
  let { title, onclose, width = 560, closeLabel = 'Close', children, actions } = $props();

  const FOCUSABLE = 'input:not([disabled]), textarea:not([disabled]), select:not([disabled]), button:not([disabled])';

  /** Focus what the dialog marks with data-autofocus, else its first field.
   * @param {HTMLElement} node */
  function focusFirst(node) {
    const previous = /** @type {HTMLElement | null} */ (document.activeElement);
    const target = /** @type {HTMLElement | null} */ (
      node.querySelector('[data-autofocus]') ?? node.querySelector('input, textarea, select') ?? node
    );
    target?.focus();
    return { destroy: () => previous?.focus?.() };
  }

  let dialog = $state(/** @type {HTMLElement | null} */ (null));

  /** @param {KeyboardEvent} e */
  function onkey(e) {
    if (e.key === 'Escape') {
      e.preventDefault();
      onclose();
      return;
    }
    if (e.key !== 'Tab' || !dialog) return;
    const items = /** @type {HTMLElement[]} */ ([...dialog.querySelectorAll(FOCUSABLE)]);
    if (!items.length) return;
    const first = items[0];
    const last = items[items.length - 1];
    if (e.shiftKey && (document.activeElement === first || !dialog.contains(document.activeElement))) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && (document.activeElement === last || !dialog.contains(document.activeElement))) {
      e.preventDefault();
      first.focus();
    }
  }
</script>

<svelte:window onkeydown={onkey} />

<div class="backdrop" role="presentation">
  <div class="dialog" role="dialog" aria-modal="true" aria-label={title} tabindex="-1" style:width="min({width}px, 100%)" bind:this={dialog} use:focusFirst>
    <header>
      <span>{title}</span>
      <button class="close" aria-label={closeLabel} title={closeLabel} onclick={onclose}><Icon name="x" size={14} /></button>
    </header>
    <div class="body">{@render children?.()}</div>
    {#if actions}
      <footer>{@render actions()}</footer>
    {/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.55);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
    z-index: 40;
  }
  .dialog {
    max-height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--surface-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.5);
    outline: none;
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
    padding: 12px 12px 8px var(--window-padding);
  }
  header span {
    flex: 1;
    min-width: 0;
    font-size: var(--text-large);
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .close {
    width: var(--title-button);
    height: var(--title-button);
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-secondary);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    flex: none;
  }
  .close:hover {
    background: var(--hover-bg);
    color: var(--text);
  }
  .body {
    min-height: 0;
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: var(--row-gap);
    padding: 4px var(--window-padding) 0;
  }
  footer {
    display: flex;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: var(--inline-gap);
    padding: var(--footer-gap) var(--window-padding) var(--window-padding);
  }
</style>
