import { describe, expect, it } from 'vitest';

import cases from '../../../crates/banc-proto/tests/invitations.json';
import day from '../invite/Day.svelte?raw';
import home from '../invite/Home.svelte?raw';
import html from '../invite/index.html?raw';
import page from '../invite/Page.svelte?raw';
import main from '../invite/main.ts?raw';
import parts from '../invite/Parts.svelte?raw';
import screen from '../invite/Screen.svelte?raw';
import vite from '../../vite.invite.config.js?raw';
import {
  bancLink,
  downloadsOf,
  installersFor,
  keyOf,
  nameOf,
  noDownloads,
  pageLink,
  pageState,
  readLink,
  systemOf,
  type Browser,
  type Invitation,
} from './invite';
import { PAGE_TEXTS } from './invite-texts';

const invitation: Invitation = {
  server: cases.server,
  token: cases.token,
  fingerprint: cases.fingerprint,
};
const fill = (link: string) =>
  link.replaceAll('{k}', cases.token).replaceAll('{a}', cases.fingerprint);
const PAGE = 'https://example.github.io/Banc/';

describe('an invitation', () => {
  it.each(cases.valid)('is read as in Rust: %s', (link) => {
    expect(readLink(fill(link))).toEqual({ invitation });
  });

  it.each(cases.refused as [string, string][])('is refused as in Rust: %s', (link, fault) => {
    expect(readLink(fill(link))).toEqual({ fault });
  });

  it('is written again for Banc, for this page and by hand', () => {
    const link = bancLink(invitation);
    expect(link).toBe(
      `banc://join?u=https%3A%2F%2Fbanc.example.com&k=${cases.token}&a=${cases.fingerprint}`,
    );
    expect(readLink(link)).toEqual({ invitation });
    const again = pageLink(`${PAGE}?x=1#something else`, invitation);
    expect(again.startsWith(`${PAGE}#u=`)).toBe(true);
    expect(readLink(again)).toEqual({ invitation });
    expect(keyOf(invitation)).toBe(`${cases.token}-${cases.fingerprint}`);
    expect(nameOf(invitation)).toBe('banc.example.com');
  });

  it('gives Banc nothing that was not checked', () => {
    const odd = pageState(`${pageLink(PAGE, invitation)}&x=%22%3Cscript%3E`);
    expect(odd).toEqual({ state: 'ready', invitation });
  });
});

describe('the page', () => {
  it('is the home page without a link only, never with a cut one', () => {
    expect(pageState(pageLink(PAGE, invitation)).state).toBe('ready');
    expect(pageState(pageLink(PAGE, invitation).slice(0, -3)).state).toBe('broken');
    expect(pageState(`${PAGE}#hello`).state).toBe('broken');
    expect(pageState(PAGE).state).toBe('home');
    expect(pageState(`${PAGE}#`).state).toBe('home');
    expect(pageState(`${PAGE}?from=chat`).state).toBe('home');
  });

  // The invitation opens a door: the page keeps it to itself.
  it('talks to nobody and remembers nothing', () => {
    const policy = /http-equiv="Content-Security-Policy"\s+content="([^"]+)"/.exec(html)?.[1];
    expect(policy?.split(/;\s*/)).toEqual([
      "default-src 'none'",
      "script-src 'self'",
      "style-src 'self'",
      "font-src 'self'",
      "img-src 'self'",
      "base-uri 'none'",
      "form-action 'none'",
    ]);
    expect(html).toContain('<meta name="referrer" content="no-referrer" />');
    // Before anything is loaded.
    expect(html.indexOf('Content-Security-Policy')).toBeLessThan(html.indexOf('<link'));
    // Only for whoever shows a preview of the link. The page loads nothing of it.
    expect(html.replace(/<meta property="og:(url|image)" [^>]+>/g, '')).not.toMatch(/https?:/);
    const forbidden =
      /fetch\(|XMLHttp|sendBeacon|WebSocket|Storage|cookie|console|import\(|https?:|\{@html/;
    expect(page).not.toMatch(forbidden);
    expect(main.replace("import('./Home.svelte')", '')).not.toMatch(forbidden);
    for (const code of [day, parts, screen]) {
      expect(code).not.toMatch(forbidden);
    }
    // Links to the repository, that a person clicks.
    expect(home.replace("'https://github.com/JulesMellot/Banc'", '')).not.toMatch(forbidden);
    // Its policy refuses a style written in a line.
    for (const code of [page, home, day, parts, screen]) {
      expect(code).not.toMatch(/\sstyle=/);
    }
  });

  it('gives a preview that says nothing of an invitation', () => {
    const image = /property="og:image" content="([^"]+)"/.exec(html)?.[1];
    expect(image).toBe('https://julesmellot.github.io/Banc/preview.png');
    expect(vite).toContain("fileName: 'preview.png'");
  });

  it('carries the sign that the server looks for', () => {
    expect(html).toContain('<meta name="banc-invitation"');
  });

  it('only uses the texts that are built into it', () => {
    const used = [...page.matchAll(/t\(\s*['`]([\w.]+)/g)]
      .map((found) => found[1]!)
      // Its end is `server` or `key`.
      .filter((key) => key !== 'invites.');
    expect(used.length).toBeGreaterThan(10);
    expect(used.filter((key) => !PAGE_TEXTS.test(key))).toEqual([]);
  });
});

const browser = (userAgent: string, more: Partial<Browser> = {}): Browser => ({
  userAgent,
  touchPoints: 0,
  ...more,
});
const MAC = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15';
const WINDOWS = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/140.0.0.0';
const UBUNTU = 'Mozilla/5.0 (X11; Ubuntu; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0';
const LINUX = 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/140.0.0.0 Safari/537.36';

describe('the computer', () => {
  it.each([
    [MAC, 0, 'mac'],
    // An iPad, which pretends.
    [MAC, 5, 'phone'],
    [WINDOWS, 0, 'windows'],
    // A laptop with a touch screen.
    [WINDOWS, 10, 'windows'],
    [UBUNTU, 0, 'linux'],
    [LINUX, 0, 'linux'],
    ['Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) Mobile/15E148', 5, 'phone'],
    ['Mozilla/5.0 (Linux; Android 16; Pixel 9) Chrome/140.0.0.0 Mobile', 5, 'phone'],
    ['Mozilla/5.0 (Linux; Android 16; SM-X910) Chrome/140.0.0.0', 5, 'phone'],
    ['Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) Chrome/140.0.0.0', 0, null],
    ['', 0, null],
  ])('%s with %i touch points', (userAgent, touchPoints, system) => {
    expect(systemOf({ userAgent, touchPoints })).toBe(system);
  });

  it('gets its installer first, and the other one beside', () => {
    expect(installersFor('mac', browser(MAC))).toEqual(['mac_apple', 'mac_intel']);
    const arm = browser(MAC, { architecture: 'arm' });
    expect(installersFor('mac', arm)).toEqual(['mac_apple', 'mac_intel']);
    const intel = browser(MAC, { architecture: 'x86' });
    expect(installersFor('mac', intel)).toEqual(['mac_intel', 'mac_apple']);
    expect(installersFor('windows', browser(WINDOWS))).toEqual(['windows']);
    expect(installersFor('linux', browser(LINUX))).toEqual(['linux_rpm', 'linux_deb']);
    expect(installersFor('linux', browser(UBUNTU))).toEqual(['linux_deb', 'linux_rpm']);
  });
});

describe('the installers', () => {
  // As `gh release view --json assets` lists them.
  const files = [
    'banc-0.19.0-1.x86_64.rpm',
    'Banc_0.19.0_aarch64.dmg',
    'banc_0.19.0_amd64.deb',
    'Banc_0.19.0_x64-setup.exe',
    'Banc_0.19.0_x64.dmg',
    'linux-x86_64.29ec1d2a41eef6cb53dba8b7476cee11',
    'update.json',
  ];

  it('are those of the version, and nothing else', () => {
    const at = 'https://github.com/JulesMellot/Banc/releases/download/v0.19.0/';
    expect(downloadsOf('0.19.0', files)).toEqual({
      mac_apple: `${at}Banc_0.19.0_aarch64.dmg`,
      mac_intel: `${at}Banc_0.19.0_x64.dmg`,
      windows: `${at}Banc_0.19.0_x64-setup.exe`,
      linux_rpm: `${at}banc-0.19.0-1.x86_64.rpm`,
      linux_deb: `${at}banc_0.19.0_amd64.deb`,
    });
  });

  it('are all there, or there is no page', () => {
    expect(() => downloadsOf('0.19.0', files.slice(1))).toThrow('linux_rpm');
    expect(() => downloadsOf('0.20.0', files)).toThrow('0.20.0');
    expect(() => downloadsOf('', files)).toThrow('not a version');
  });

  it('lead to the releases without a version', () => {
    expect(new Set(Object.values(noDownloads())).size).toBe(1);
  });
});
