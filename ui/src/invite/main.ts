// The page that an invitation links to. A static page of its own, hosted
// beside the installers and never by a Banc server: see docs/server.md.
import { mount } from 'svelte';

import '../styles.css';
import Page from './Page.svelte';

const dark = window.matchMedia('(prefers-color-scheme: dark)');
function applyTheme() {
  document.documentElement.dataset.theme = dark.matches ? 'dark' : 'light';
}
applyTheme();
dark.addEventListener('change', applyTheme);

export default mount(Page, { target: document.getElementById('page')! });
