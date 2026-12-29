// The page that an invitation links to: what the link holds, and what to
// propose to whoever opens it. Without a link it is the home page. The page runs in any browser, sends nothing
// anywhere, and never writes the invitation down.

export interface Invitation {
  /** Address of the server, without a slash at its end. */
  server: string;
  token: string;
  /** Of the admin key of the team. */
  fingerprint: string;
}

/** The same names as `InviteError` in `banc_proto::invite`. */
export type InvitationFault =
  'not_a_link' | 'missing' | 'repeated' | 'server' | 'insecure' | 'token' | 'fingerprint';

export type Reading = { invitation: Invitation } | { fault: InvitationFault };

const LINK = 'banc://join?';
// 32 and 16 bytes in base32. The last character only holds the last bits.
const TOKEN = /^[a-z2-7]{51}[aq]$/;
const FINGERPRINT = /^[a-z2-7]{25}[aeimquy4]$/;

/**
 * Reads either link, with the same answers as `Invite::parse_link` in Rust:
 * both are tested on `crates/banc-proto/tests/invitations.json`.
 */
export function readLink(text: string): Reading {
  const link = text.trim();
  let values: string;
  if (link.startsWith(LINK)) {
    values = link.slice(LINK.length);
  } else {
    const at = link.indexOf('#');
    const [page = ''] = link.split(/[?#]/);
    if (at < 0 || 'fault' in readServer(page)) {
      return { fault: 'not_a_link' };
    }
    values = link.slice(at + 1);
  }
  const found = new Map<string, string>();
  for (const pair of values.split('&')) {
    const [name = '', ...rest] = pair.split('=');
    if (!['u', 'k', 'a'].includes(name)) continue;
    if (found.has(name)) return { fault: 'repeated' };
    found.set(name, rest.join('='));
  }
  const [u, k, a] = ['u', 'k', 'a'].map((name) => found.get(name));
  if (u === undefined || k === undefined || a === undefined) {
    return { fault: 'missing' };
  }
  let address: string;
  try {
    address = decodeURIComponent(u);
  } catch {
    return { fault: 'server' };
  }
  const server = readServer(address);
  if ('fault' in server) return server;
  const [token, fingerprint] = [k.trim().toLowerCase(), a.trim().toLowerCase()];
  if (!TOKEN.test(token)) return { fault: 'token' };
  if (!FINGERPRINT.test(fingerprint)) return { fault: 'fingerprint' };
  return { invitation: { server: server.address, token, fingerprint } };
}

/** As `normalize_server` in Rust. */
function readServer(text: string): { address: string } | { fault: 'server' | 'insecure' } {
  const address = text.trim().replace(/\/+$/, '');
  const [, scheme, rest = ''] = /^(https?):\/\/(.*)$/s.exec(address) ?? [];
  const [authority = ''] = rest.split('/');
  const [, host = ''] = /^(\[[^\]]*\]|[^:[\]]*)(?::\d{1,5})?$/.exec(authority) ?? [];
  // eslint-disable-next-line no-control-regex
  if (!scheme || host === '' || authority.includes('@') || /[?#\s\u0000-\u001f\u007f]/.test(rest)) {
    return { fault: 'server' };
  }
  if (scheme === 'http' && !['localhost', '127.0.0.1', '[::1]'].includes(host)) {
    return { fault: 'insecure' };
  }
  return { address };
}

function valuesOf({ server, token, fingerprint }: Invitation): string {
  return `u=${encodeURIComponent(server)}&k=${token}&a=${fingerprint}`;
}

/** What opens Banc. Written again from what was read, whatever the link was. */
export const bancLink = (invitation: Invitation) => LINK + valuesOf(invitation);

/** This page again, for the clipboard or another computer. */
export function pageLink(href: string, invitation: Invitation): string {
  const [page = ''] = href.split(/[?#]/);
  return `${page}#${valuesOf(invitation)}`;
}

/** What a person pastes in Banc, beside the address of the server. */
export const keyOf = ({ token, fingerprint }: Invitation) => `${token}-${fingerprint}`;

/** The server as a person knows it. */
export const nameOf = ({ server }: Invitation) => server.replace(/^https?:\/\//, '');

export type PageState =
  | { state: 'ready'; invitation: Invitation }
  /** Cut on its way, or changed. */
  | { state: 'broken' }
  /** Someone who came without an invitation: the home page. */
  | { state: 'home' };

/** Whatever follows `#` was meant as an invitation: never the home page then. */
export function pageState(href: string): PageState {
  const reading = readLink(href);
  if ('invitation' in reading) {
    return { state: 'ready', invitation: reading.invitation };
  }
  return { state: /#./.test(href) ? 'broken' : 'home' };
}

export type System = 'mac' | 'windows' | 'linux';

/** What a browser says of its computer. */
export interface Browser {
  userAgent: string;
  touchPoints: number;
  /** Chromium only: the architecture of the processor, once asked for. */
  architecture?: string;
}

/** `phone`: also a tablet. `null`: not one that Banc knows. */
export function systemOf({ userAgent, touchPoints }: Browser): System | 'phone' | null {
  if (/Android|iPhone|iPad|iPod|Mobile/i.test(userAgent)) return 'phone';
  // An iPad says that it is a Mac. No Mac has a touch screen.
  if (/Macintosh/.test(userAgent)) return touchPoints > 1 ? 'phone' : 'mac';
  if (/Windows/.test(userAgent)) return 'windows';
  if (/Linux/.test(userAgent)) return 'linux';
  return null;
}

export type Installer = 'mac_apple' | 'mac_intel' | 'windows' | 'linux_rpm' | 'linux_deb';

/** Which installer to propose, and the one to keep at hand. */
export function installersFor(
  system: System,
  { userAgent, architecture }: Browser,
): [Installer, ...Installer[]] {
  switch (system) {
    case 'windows':
      return ['windows'];
    case 'linux':
      // Resolve is made for Rocky Linux.
      return /Ubuntu|Debian/i.test(userAgent)
        ? ['linux_deb', 'linux_rpm']
        : ['linux_rpm', 'linux_deb'];
    case 'mac':
      // Every Mac says "Intel" in its user agent. Only Chromium tells, and
      // only when asked: otherwise the most common one first.
      return architecture === 'x86' ? ['mac_intel', 'mac_apple'] : ['mac_apple', 'mac_intel'];
  }
}

const FILES: Record<Installer, RegExp> = {
  mac_apple: /^Banc_[\d.]+_aarch64\.dmg$/,
  mac_intel: /^Banc_[\d.]+_x64\.dmg$/,
  windows: /^Banc_[\d.]+_x64-setup\.exe$/,
  linux_rpm: /^banc-[\d.]+-\d+\.x86_64\.rpm$/,
  linux_deb: /^banc_[\d.]+_amd64\.deb$/,
};

const RELEASES = 'https://github.com/JulesMellot/Banc/releases';

export type Downloads = Record<Installer, string>;

/**
 * The address of each installer of a version, from the files that its release
 * really has. Used when the page is built: it asks nobody afterwards. Throws
 * rather than let a page go out with a button that leads nowhere.
 */
export function downloadsOf(version: string, files: string[]): Downloads {
  if (!/^\d+\.\d+\.\d+$/.test(version)) {
    throw new Error(`not a version: ${version}`);
  }
  const address = (installer: Installer) => {
    const found = files.filter((name) => FILES[installer].test(name) && name.includes(version));
    if (found.length !== 1) {
      throw new Error(`${found.length} files for ${installer} in the release ${version}`);
    }
    return `${RELEASES}/download/v${version}/${found[0]}`;
  };
  return Object.fromEntries(
    (Object.keys(FILES) as Installer[]).map((one) => [one, address(one)]),
  ) as Downloads;
}

/** Without a version (development, tests), the list of the releases. */
export function noDownloads(): Downloads {
  return Object.fromEntries(
    Object.keys(FILES).map((one) => [one, `${RELEASES}/latest`]),
  ) as Downloads;
}
