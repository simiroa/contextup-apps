import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 1424, strictPort: true },
  build: { target: 'chrome120', outDir: 'dist', emptyOutDir: true },
});
