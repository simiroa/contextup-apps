<script>
  /** @type {{ label: string, children?: any }} */
  let { label, children } = $props();
</script>

<label class="field-row">
  <span>{label}</span>
  {@render children?.()}
</label>

<style>
  .field-row {
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  span {
    font-size: var(--text-label);
    color: var(--text-secondary);
  }
</style>
