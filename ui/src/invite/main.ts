import { readLanguage } from '../lib/language';
import { useLanguage } from '../lib/i18n/current.svelte';
// The page that an invitation links to, and the home page for whoever comes
// without one. A static page of its own, hosted beside the installers and never
// by a Banc server: see docs/server.md.
import { mount, unmount } from 'svelte';

import { t } from '../lib/i18n';
import { pageState } from '../lib/invite';
import '../styles.css';
import Page from './Page.svelte';

const dark = window.matchMedia('(prefers-color-scheme: dark)');
function applyTheme() {
  document.documentElement.dataset.theme = dark.matches ? 'dark' : 'light';
}
applyTheme();
dark.addEventListener('change', applyTheme);

const target = document.getElementById('page')!;
let shown: { home: boolean; page?: Record<string, unknown> } | null = null;

/** The page follows its address by itself: only the home page is another one. */
async function show() {
  const home = pageState(window.location.href).state === 'home';
  if (shown?.home === home) return;
  if (shown?.page) void unmount(shown.page);
  const next: typeof shown = { home };
  shown = next;
  if (home) {
    // A file apart: someone who was invited does not load it.
    const { default: Home } = await import('./Home.svelte');
    if (shown === next) next.page = mount(Home, { target });
  } else {
    useLanguage(readLanguage());
    document.title = t('page.title');
    next.page = mount(Page, { target });
  }
}
void show();
window.addEventListener('hashchange', () => void show());
