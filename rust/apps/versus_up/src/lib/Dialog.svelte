<script lang="ts">
  import type { Snippet } from 'svelte';

  // `wide` for a review with a picture beside it; `sticky` keeps a stray click outside from
  // throwing away work.
  let { title, onclose, children, buttons, wide = false, sticky = false }: { title: string; onclose: () => void; children: Snippet; buttons: Snippet; wide?: boolean; sticky?: boolean } = $props();

  /** Focus the first field, or the dialog itself, so Escape and typing work at once. */
  function focus(node: HTMLElement) {
    (node.querySelector<HTMLElement>('input, select') ?? node).focus();
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && onclose()} />

<div class="backdrop" role="presentation" onmousedown={(e) => !sticky && e.target === e.currentTarget && onclose()}>
  <div class="dialog" class:wide role="dialog" aria-modal="true" aria-label={title} tabindex="-1" use:focus>
    <h2>{title}</h2>
    <div class="body">{@render children()}</div>
    <div class="buttons">{@render buttons()}</div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
    background: rgba(0, 0, 0, 0.55);
  }
  .dialog {
    width: min(480px, 100%);
    max-height: 100%;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 20px;
    background: var(--surface-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.5);
  }
  .dialog.wide {
    width: min(1040px, 100%);
  }
  h2 {
    margin: 0;
    font-size: var(--text-large);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: var(--row-gap);
    overflow: auto;
    padding: 2px;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--inline-gap);
  }
</style>
