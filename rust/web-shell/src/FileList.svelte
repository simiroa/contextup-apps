<script>
  // A list of files with + / − beside it, taking files dropped from Explorer (Tauri's file-drop
  // events, which cover the whole window). Rows are selected like in Explorer; each can carry a
  // note under its name (a result, a warning, an error).
  import { getCurrentWebview } from '@tauri-apps/api/webview';

  /** @type {{
   *   items: { key: string, name: string, title?: string, note?: string, tone?: 'muted' | 'accent' | 'success' | 'warning' | 'error' }[],
   *   selected?: string[], disabled?: boolean, label?: string, emptyText?: string, addLabel?: string, removeLabel?: string,
   *   onadd?: () => void, onremove?: (keys: string[]) => void, ondropfiles?: (paths: string[]) => void }} */
  let { items, selected = $bindable([]), disabled = false, label = 'Files', emptyText = '', addLabel = 'Add files',
    removeLabel = 'Remove selected', onadd, onremove, ondropfiles } = $props();

  let dropping = $state(false);
  let anchor = '';

  const chosen = $derived(new Set(selected));
  const removable = $derived(!disabled && items.some((i) => chosen.has(i.key)));

  $effect(() => {
    let stop = () => {};
    let gone = false;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const drag = event.payload;
        dropping = drag.type === 'enter' || drag.type === 'over';
        if (drag.type === 'drop') ondropfiles?.(drag.paths);
      })
      .then((un) => (gone ? un() : (stop = un)));
    return () => {
      gone = true;
      stop();
    };
  });

  /** @param {string} key @param {MouseEvent | KeyboardEvent} event */
  function select(key, event) {
    const keys = items.map((i) => i.key);
    if (event.shiftKey && keys.includes(anchor)) {
      const [a, b] = [keys.indexOf(anchor), keys.indexOf(key)].sort((x, y) => x - y);
      selected = keys.slice(a, b + 1);
      return;
    }
    anchor = key;
    if (event.ctrlKey || event.metaKey) {
      selected = chosen.has(key) ? selected.filter((k) => k !== key) : [...selected, key];
    } else {
      selected = [key];
    }
  }

  function remove() {
    if (!removable) return;
    onremove?.(items.map((i) => i.key).filter((k) => chosen.has(k)));
    selected = [];
  }

  /** @param {KeyboardEvent} event @param {number} index */
  function onkey(event, index) {
    if (event.key === 'Delete') {
      remove();
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const next = items[index + (event.key === 'ArrowDown' ? 1 : -1)];
      if (!next) return;
      select(next.key, event);
      const row = /** @type {HTMLElement} */ (event.currentTarget);
      const sibling = event.key === 'ArrowDown' ? row.nextElementSibling : row.previousElementSibling;
      /** @type {HTMLElement | null} */ (sibling)?.focus();
    } else if (event.key === ' ' || event.key === 'Enter') {
      event.preventDefault();
      select(items[index].key, event);
    } else if (event.key === 'a' && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      selected = items.map((i) => i.key);
    }
  }
</script>

<div class="file-list">
  <div class="well" class:dropping>
    {#if items.length === 0}
      <div class="empty">{emptyText}</div>
    {:else}
      <ul role="listbox" aria-multiselectable="true" aria-label={label}>
        {#each items as item, index (item.key)}
          <li role="option" aria-selected={chosen.has(item.key)} title={item.title ?? item.name}
            tabindex={chosen.has(item.key) || (selected.length === 0 && index === 0) ? 0 : -1}
            onclick={(e) => select(item.key, e)} onkeydown={(e) => onkey(e, index)}>
            <span class="name">{item.name}</span>
            {#if item.note}<span class="note {item.tone ?? 'muted'}">{item.note}</span>{/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
  <div class="side">
    <button title={addLabel} aria-label={addLabel} {disabled} onclick={() => onadd?.()}>
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>
    </button>
    <button title={removeLabel} aria-label={removeLabel} disabled={!removable} onclick={remove}>
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M5 12h14" /></svg>
    </button>
  </div>
</div>

<style>
  .file-list {
    flex: 1;
    min-height: 0;
    display: flex;
    gap: var(--inline-gap);
  }
  .well {
    flex: 1;
    min-width: 0;
    overflow: auto;
    background: var(--inset-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    padding: 4px;
  }
  .dropping {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .empty {
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: var(--group-padding);
    text-align: center;
    color: var(--text-muted);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: flex;
    flex-direction: column;
    padding: 6px 8px;
    border-radius: var(--radius-inner);
    cursor: default;
  }
  li:hover {
    background: var(--hover-bg);
  }
  li[aria-selected='true'] {
    background: var(--selected-bg);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    font-size: var(--text-label);
    overflow-wrap: anywhere;
  }
  .muted {
    color: var(--text-muted);
  }
  .accent {
    color: var(--accent-fore);
  }
  .success {
    color: var(--success-fore);
  }
  .warning {
    color: var(--warning-fore);
  }
  .error {
    color: var(--error-fore);
  }
  li[aria-selected='true'] .muted {
    color: var(--text-secondary);
  }
  .side {
    display: flex;
    flex-direction: column;
    gap: var(--inline-gap);
  }
  .side button {
    width: var(--control-height);
    height: var(--control-height);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
    background: var(--surface-subtle);
    cursor: pointer;
  }
  .side button:hover:not(:disabled) {
    background: var(--hover-bg);
  }
  .side button:disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
