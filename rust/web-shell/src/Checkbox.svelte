<script>
  import Icon from './Icon.svelte';

  /** @type {{ label: string, checked?: boolean, disabled?: boolean, onchange?: (v: boolean) => void }} */
  let { label, checked = $bindable(false), disabled = false, onchange } = $props();
</script>

<label class="check" class:disabled>
  <input type="checkbox" bind:checked {disabled} onchange={() => onchange?.(checked)} />
  <span class="box">{#if checked}<Icon name="check" size={12} />{/if}</span>
  <span>{label}</span>
</label>

<style>
  .check {
    display: inline-flex;
    align-items: center;
    gap: var(--inline-gap);
    cursor: pointer;
    min-height: 24px;
    align-self: flex-start;
  }
  input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
  .box {
    width: 18px;
    height: 18px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--radius-inner);
    border: 1px solid var(--selected-bg);
    background: var(--field-bg);
    color: var(--on-accent);
  }
  input:checked + .box {
    background: var(--accent);
    border-color: var(--accent);
  }
  input:focus-visible + .box {
    outline: 2px solid var(--accent-fore);
    outline-offset: 1px;
  }
  .disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
