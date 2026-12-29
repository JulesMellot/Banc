// The page of a link to an export: see crates/banc-server/src/review. Built
// apart from the web admin, and served by the server under /review/.
import { mount } from 'svelte';

import '../styles.css';
import Page from './Page.svelte';

mount(Page, { target: document.getElementById('page')! });
// Another link in the same tab.
window.addEventListener('hashchange', () => window.location.reload());
