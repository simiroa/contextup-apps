<script lang="ts">
  // A product's picture, or its category's icon.
  import Glyph from './Glyph.svelte';

  let { image, icon, alt = '', size = 48 }: { image: string | null | undefined; icon: string; alt?: string; size?: number } = $props();
</script>

<span class="photo">
  {#if image}
    <img src={image} {alt} />
  {:else}
    <Glyph name={icon} {size} />
  {/if}
</span>

<style>
  .photo {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    border-radius: inherit;
    background: var(--surface-bg);
    color: var(--text-tertiary);
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
</style>
