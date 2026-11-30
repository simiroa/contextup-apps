<script lang="ts">
  // A picture from the Rust side. It is fetched only while on screen and freed when it leaves,
  // so a batch of hundreds of pages holds only what is visible.
  import { invoke } from '@tauri-apps/api/core';

  let { command, args, version, alt = '', lazy = false, children, onfail }: {
    command: 'thumb' | 'page_picture';
    args: Record<string, unknown>;
    /** Changes when the picture must be made again. */
    version: string;
    alt?: string;
    lazy?: boolean;
    /** Drawn over the picture, in its own box. */
    children?: any;
    onfail?: (error: unknown) => void;
  } = $props();

  let url = $state('');
  let visible = $state(false);

  function watch(node: HTMLElement) {
    if (!lazy) {
      visible = true;
      return;
    }
    const observer = new IntersectionObserver((entries) => (visible = entries[entries.length - 1].isIntersecting), { rootMargin: '200px' });
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  // The key keeps a new but equal `args` object from fetching again.
  const key = $derived(visible ? `${command} ${version}` : '');

  $effect(() => {
    if (!key) return;
    let gone = false;
    let made = '';
    invoke<ArrayBuffer>(command, $state.snapshot(args) as Record<string, unknown>)
      .then((bytes) => {
        if (gone) return;
        made = URL.createObjectURL(new Blob([bytes], { type: 'image/jpeg' }));
        url = made;
      })
      .catch((e) => {
        if (!gone) onfail?.(e);
      });
    return () => {
      gone = true;
      url = '';
      if (made) URL.revokeObjectURL(made);
    };
  });
</script>

<span class="holder" use:watch>
  {#if url}
    <span class="box">
      <img src={url} {alt} draggable="false" />
      {@render children?.()}
    </span>
  {/if}
</span>

<style>
  .holder {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 100%;
    height: 100%;
    min-height: 0;
    min-width: 0;
    container-type: size;
  }
  .box {
    position: relative;
    display: inline-block;
    line-height: 0;
  }
  img {
    max-width: 100cqw;
    max-height: 100cqh;
    user-select: none;
  }
</style>
