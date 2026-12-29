import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  plugins: [svelte()],
  build: {
    // Colors are written in OKLCH: an engine older than that gets plain values.
    cssTarget: ['chrome100', 'safari14'],
  },
  server: {
    // `cargo xtask dev-server` listens there (dev/server.toml).
    proxy: { '/api': 'http://127.0.0.1:8080' },
  },
  test: {
    include: ['src/**/*.test.ts'],
    // colors.test.ts reads the tokens.
    css: true,
  },
});
