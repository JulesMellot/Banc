import { languageOf, readLanguage } from './lib/language';
import { useLanguage } from './lib/i18n/current.svelte';
import { invoke } from '@tauri-apps/api/core';
import { mount } from 'svelte';

import './styles.css';
import App from './App.svelte';

import { inWindow } from './lib/agent';
import { api } from './lib/api';

// The window sits beside Resolve, which is dark. The browser follows the system.
const dark = window.matchMedia('(prefers-color-scheme: dark)');
function applyTheme() {
  document.documentElement.dataset.theme = inWindow() || dark.matches ? 'dark' : 'light';
}
applyTheme();
dark.addEventListener('change', applyTheme);

let nextReport = 0;
function report(rejection: boolean, line = 0, column = 0) {
  // Avoid loops if rendering the error state itself fails.
  const now = Date.now();
  if (now < nextReport) return;
  nextReport = now + 5000;
  const issue = { rejection, line, column };
  const sent = inWindow() ? invoke('interface_error', { issue }) : api.interfaceError(issue);
  void sent.catch(() => undefined);
}
window.addEventListener('error', (event) => report(false, event.lineno, event.colno));
window.addEventListener('unhandledrejection', () => report(true));

const target = document.getElementById('app');
if (!target) {
  throw new Error('#app element missing from index.html');
}

async function start(target: HTMLElement) {
  if (inWindow()) {
    const saved = await invoke<string>('language').catch(() => null);
    useLanguage(languageOf(saved, navigator.languages));
  } else useLanguage(readLanguage());
  mount(App, { target });
}
void start(target);
