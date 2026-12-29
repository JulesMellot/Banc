// The page of the invitations, built apart from the window and the web admin:
// `BANC_VERSION` and `BANC_FILES` (one name per line) give the installers of a
// release. Without them, its buttons lead to the list of the releases.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

import { downloadsOf, noDownloads } from './src/lib/invite.ts';
import { PAGE_TEXTS } from './src/lib/invite-texts.ts';

const version = process.env.BANC_VERSION;
const files = (process.env.BANC_FILES ?? '').split('\n').map((name) => name.trim());
const downloads = version ? downloadsOf(version, files) : noDownloads();

const FRENCH = fileURLToPath(new URL('./src/lib/i18n/fr.json', import.meta.url));
const HOME = '\0home-texts';
const textsOf = (pattern) =>
  Object.fromEntries(
    Object.entries(JSON.parse(readFileSync(FRENCH, 'utf8'))).filter(([key]) => pattern.test(key)),
  );

/** The page is public and small: only its own texts go in it. Those of the home
    page go in the file of the home page, which imports the same `fr.json`. */
const ownTexts = {
  name: 'own-texts',
  enforce: 'pre',
  resolveId(source, importer) {
    return source.endsWith('/fr.json') && importer?.endsWith('/i18n/home.ts') ? HOME : null;
  },
  load(id) {
    return id === HOME ? `export default ${JSON.stringify(textsOf(/^site\./))}` : null;
  },
  transform(_, id) {
    return id.endsWith('/i18n/fr.json') ? JSON.stringify(textsOf(PAGE_TEXTS)) : null;
  },
};

/** The picture of a link preview: nothing in the page loads it. */
const preview = {
  name: 'preview',
  generateBundle() {
    const source = readFileSync(new URL('./src/invite/preview.png', import.meta.url));
    this.emitFile({ type: 'asset', fileName: 'preview.png', source });
  },
};

export default defineConfig({
  root: fileURLToPath(new URL('./src/invite', import.meta.url)),
  // Served under the name of the repository.
  base: './',
  publicDir: fileURLToPath(new URL('./public', import.meta.url)),
  plugins: [ownTexts, preview, svelte()],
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
