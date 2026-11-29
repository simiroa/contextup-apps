<script>
  import Icon from './Icon.svelte';

  /** @type {{ options: string[], value?: string, disabled?: boolean, onchange?: (v: string) => void }} */
  let { options, value = $bindable(''), disabled = false, onchange } = $props();
</script>

<span class="select">
  <select bind:value {disabled} onchange={() => onchange?.(value)}>
    {#each options as option}
      <option value={option}>{option}</option>
    {/each}
  </select>
  <span class="chevron"><Icon name="chevron-down" size={14} /></span>
</span>

<style>
  .select {
    position: relative;
    display: block;
  }
  select {
    appearance: none;
    width: 100%;
    height: var(--control-height);
    padding: 0 36px 0 12px;
    background: var(--field-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
    cursor: pointer;
  }
  select:hover {
    border-color: var(--selected-bg);
  }
  select:focus {
    outline: none;
    border-color: var(--accent);
  }
  option {
    background: var(--surface-subtle);
    color: var(--text);
  }
  .chevron {
    position: absolute;
    right: 12px;
    top: 50%;
    transform: translateY(-50%);
    color: var(--text-muted);
    pointer-events: none;
  }
</style>
