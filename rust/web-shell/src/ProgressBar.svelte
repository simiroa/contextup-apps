<script>
  /** @type {{ value?: number, tone?: 'accent' | 'success' | 'error', label?: string }} */
  let { value = 0, tone = 'accent', label = 'Progress' } = $props();
  const pct = $derived(Math.round(Math.max(0, Math.min(1, value)) * 100));
</script>

<div class="track" role="progressbar" aria-label={label} aria-valuemin="0" aria-valuemax="100" aria-valuenow={pct}>
  <div class="fill {tone}" style:width="{pct}%"></div>
</div>

<style>
  .track {
    height: 6px;
    border-radius: 3px;
    background: var(--field-bg);
    overflow: hidden;
    flex: none;
  }
  .fill {
    height: 100%;
    border-radius: 3px;
    background: var(--accent);
    transition: width 0.2s ease;
  }
  .success {
    background: var(--success-fore);
  }
  .error {
    background: var(--error-fore);
  }
</style>
