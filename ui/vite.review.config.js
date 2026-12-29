// The page of a link to an export, built apart from the web admin: people from
// outside of the team load it, and nothing of the admin goes with it.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

import { REVIEW_TEXTS } from './src/lib/review-texts.ts';

const at = (path) => fileURLToPath(new URL(path, import.meta.url));

const ownTexts = {
  name: 'own-texts',
  enforce: 'pre',
  transform(code, id) {
    if (!/\/i18n\/[^/]+\.json$/.test(id) || id.endsWith('/languages.json')) return null;
    const texts = Object.entries(JSON.parse(code)).filter(([key]) => REVIEW_TEXTS.test(key));
    return JSON.stringify(Object.fromEntries(texts));
  },
};

/** The rest of `public` is for the web admin. */
const icon = {
  name: 'icon',
  generateBundle() {
    const source = readFileSync(at('./public/favicon.svg'));
    this.emitFile({ type: 'asset', fileName: 'favicon.svg', source });
  },
};

export default defineConfig({
  root: at('./src/review'),
  base: '/review/',
  publicDir: false,
  plugins: [ownTexts, icon, svelte()],
  build: {
    outDir: at('./dist/review'),
    emptyOutDir: true,
    cssTarget: ['chrome100', 'safari14'],
    // The policy of the page refuses what is written inside it.
    assetsInlineLimit: 0,
    modulePreload: false,
    rollupOptions: {
      input: { index: at('./src/review/index.html'), worker: at('./src/review/worker.ts') },
      output: {
        // A service worker keeps its address, and only rules what is under it.
        entryFileNames: ({ name }) => (name === 'worker' ? 'worker.js' : 'assets/[name]-[hash].js'),
      },
    },
  },
});
