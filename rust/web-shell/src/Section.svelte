<script>
  // A flat section: a title and its content, no surface of its own (hub rule).
  /** @type {{ title?: string, grow?: boolean, head?: any, children?: any }} */
  let { title = '', grow = false, head, children } = $props();
</script>

<section class:grow>
  {#if head}
    <div class="head">{@render head()}</div>
  {:else if title}
    <h2>{title}</h2>
  {/if}
  {@render children?.()}
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--row-gap);
    min-height: 0;
  }
  .grow {
    flex: 1;
  }
  h2,
  .head {
    margin: 0;
    font-size: var(--text-strong);
    font-weight: 600;
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
  }
</style>
