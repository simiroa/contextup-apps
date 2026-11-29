<script>
  import Icon from './Icon.svelte';

  /** @type {{ role?: 'primary' | 'secondary' | 'ghost' | 'danger', icon?: string, label?: string,
   *   disabled?: boolean, title?: string, onclick?: (e: MouseEvent) => void, children?: any }} */
  let { role = 'secondary', icon = '', label = '', disabled = false, title = '', onclick, children } = $props();
</script>

<button class="btn {role}" class:icon-only={!label && !children} {disabled} {title} aria-label={!label && !children ? title : undefined} {onclick}>
  {#if icon}<Icon name={icon} />{/if}
  {#if label}<span>{label}</span>{/if}
  {@render children?.()}
</button>

<style>
  .btn {
    height: var(--control-height);
    padding: 0 14px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    border-radius: var(--radius-field);
    border: 1px solid var(--border);
    background: var(--surface-subtle);
    color: var(--text);
    font-size: var(--text-body);
    white-space: nowrap;
    cursor: pointer;
    flex: none;
  }
  .btn:hover:not(:disabled) {
    background: var(--hover-bg);
  }
  .btn:active:not(:disabled) {
    background: var(--selected-bg);
  }
  .btn:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .icon-only {
    width: var(--control-height);
    padding: 0;
  }
  .primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
  }
  .primary:hover:not(:disabled) {
    background: var(--accent-hover);
    border-color: var(--accent-hover);
  }
  .ghost {
    background: transparent;
    border-color: transparent;
    color: var(--text-secondary);
  }
  .ghost:hover:not(:disabled) {
    color: var(--text);
  }
  .danger {
    background: transparent;
    border-color: transparent;
    color: var(--error-fore);
  }
</style>
