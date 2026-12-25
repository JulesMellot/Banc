// The page of the invitations, built apart from the window and the web admin:
// `BANC_VERSION` and `BANC_FILES` (one name per line) give the installers of a
// release. Without them, its buttons lead to the list of the releases.
import { fileURLToPath } from 'node:url';

import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

import { downloadsOf, noDownloads } from './src/lib/invite.ts';
import { PAGE_TEXTS } from './src/lib/invite-texts.ts';

const version = process.env.BANC_VERSION;
const files = (process.env.BANC_FILES ?? '').split('\n').map((name) => name.trim());
const downloads = version ? downloadsOf(version, files) : noDownloads();

/** The page is public and small: only its own texts go in it. */
const ownTexts = {
  name: 'own-texts',
  enforce: 'pre',
  transform(code, id) {
    if (!id.endsWith('/i18n/fr.json')) return null;
    const texts = Object.entries(JSON.parse(code));
    return JSON.stringify(Object.fromEntries(texts.filter(([key]) => PAGE_TEXTS.test(key))));
  },
};

export default defineConfig({
  root: fileURLToPath(new URL('./src/invite', import.meta.url)),
  // Served under the name of the repository.
  base: './',
  publicDir: fileURLToPath(new URL('./public', import.meta.url)),
  plugins: [ownTexts, svelte()],
  define: { __DOWNLOADS__: JSON.stringify(downloads) },
  build: {
    outDir: fileURLToPath(new URL('./dist-invite', import.meta.url)),
    emptyOutDir: true,
    cssTarget: ['chrome100', 'safari14'],
    // The policy of the page refuses what is written inside it.
    assetsInlineLimit: 0,
    modulePreload: false,
  },
});
