<script>
  // An inset surface for lists, previews and placeholders (the Qt shell's "well").
  /** @type {{ grow?: boolean, padded?: boolean, children?: any }} */
  let { grow = false, padded = true, children } = $props();
</script>

<div class="well" class:grow class:padded>
  {@render children?.()}
</div>

<style>
  .well {
    background: var(--inset-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    min-height: 0;
    overflow: auto;
  }
  .padded {
    padding: var(--group-padding);
  }
  .grow {
    flex: 1;
  }
</style>
