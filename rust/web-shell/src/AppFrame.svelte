<script>
  // The window shell every native app shares: a title bar you can drag (the window has no system
  // frame), the body, and a bottom row with the status on the left and the actions on the right.
  // Same layout as the Qt shell's build_window_frame.
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import Icon from './Icon.svelte';
  import ManualDialog from './ManualDialog.svelte';

  /** @type {{ title: string, status?: string, manual?: string, children?: any, actions?: any }} */
  let { title, status = '', manual = '', children, actions } = $props();

  const win = getCurrentWindow();
  let maximized = $state(false);
  let manualOpen = $state(false);

  $effect(() => {
    let stop = () => {};
    win.isMaximized().then((v) => (maximized = v));
    win.onResized(async () => (maximized = await win.isMaximized())).then((un) => (stop = un));
    return () => stop();
  });
</script>

<div class="frame">
  <header class="titlebar" data-tauri-drag-region>
    <span class="title" data-tauri-drag-region>{title}</span>
    <div class="chrome">
      {#if manual}
        <button class="chrome-btn" title="Manual" aria-label="Manual" onclick={() => (manualOpen = true)}><Icon name="help" size={14} /></button>
      {/if}
      <button class="chrome-btn" title="Minimize" aria-label="Minimize" onclick={() => win.minimize()}><Icon name="minus" size={14} /></button>
      <button class="chrome-btn" title={maximized ? 'Restore' : 'Maximize'} aria-label={maximized ? 'Restore' : 'Maximize'} onclick={() => win.toggleMaximize()}>
        <Icon name={maximized ? 'restore' : 'square'} size={13} />
      </button>
      <button class="chrome-btn close" title="Close" aria-label="Close" onclick={() => win.close()}><Icon name="x" size={14} /></button>
    </div>
  </header>

  <main class="body">
    {@render children?.()}
  </main>

  <footer class="footer">
    <span class="status" title={status}>{status}</span>
    <div class="actions">{@render actions?.()}</div>
  </footer>
</div>

{#if manualOpen}
  <ManualDialog {title} markdown={manual} onclose={() => (manualOpen = false)} />
{/if}

<style>
  .frame {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--app-bg);
  }
  .titlebar {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
    padding: 12px 12px 0 var(--window-padding);
    min-height: 44px;
  }
  .title {
    flex: 1;
    font-size: var(--text-large);
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chrome {
    display: flex;
    gap: 2px;
  }
  .chrome-btn {
    width: var(--title-button);
    height: var(--title-button);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }
  .chrome-btn:hover {
    background: var(--hover-bg);
    color: var(--text);
  }
  .chrome-btn.close:hover {
    background: var(--error);
    color: #fff;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: var(--section-gap);
    padding: var(--header-body-gap) var(--window-padding) 0;
    overflow: auto;
  }
  .footer {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
    padding: var(--footer-gap) var(--window-padding) var(--window-padding);
  }
  .status {
    flex: 1;
    min-width: 0;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .actions {
    display: flex;
    gap: var(--inline-gap);
  }
</style>
