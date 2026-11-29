<script>
  // The app's manual.md in a dialog, like the Qt shell's ManualDialog.
  import { marked } from 'marked';
  import Icon from './Icon.svelte';

  /** @type {{ title: string, markdown: string, onclose: () => void }} */
  let { title, markdown, onclose } = $props();

  // The manual ships with the app (it is not user input), so rendering its HTML is safe.
  const html = $derived(marked.parse(markdown, { async: false }));

  /** @param {KeyboardEvent} e */
  function onkey(e) {
    if (e.key === 'Escape') onclose();
  }
</script>

<svelte:window onkeydown={onkey} />

<div class="backdrop" role="presentation" onclick={onclose}>
  <div class="dialog" role="dialog" aria-modal="true" aria-label="{title} manual" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={onkey}>
    <header>
      <span>{title}</span>
      <button class="close" aria-label="Close manual" onclick={onclose}><Icon name="x" size={14} /></button>
    </header>
    <article>{@html html}</article>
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
    z-index: 50;
  }
  .dialog {
    width: min(760px, 100%);
    max-height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--surface-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.5);
  }
  header {
    display: flex;
    align-items: center;
    padding: 16px 12px 8px 20px;
    font-size: var(--text-large);
    font-weight: 600;
  }
  header span {
    flex: 1;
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
  }
  .close:hover {
    background: var(--hover-bg);
  }
  article {
    padding: 0 20px 20px;
    overflow: auto;
    user-select: text;
    color: var(--text-secondary);
  }
  article :global(h1) {
    font-size: var(--text-h2);
    color: var(--text);
    margin: 8px 0 12px;
  }
  article :global(h2) {
    font-size: var(--text-large);
    color: var(--text);
    margin: 20px 0 8px;
  }
  article :global(code) {
    font-family: var(--font-mono);
    background: var(--inset-bg);
    padding: 1px 5px;
    border-radius: var(--radius-inner);
  }
  article :global(a) {
    color: var(--accent-fore);
  }
  article :global(li) {
    margin: 4px 0;
  }
</style>
