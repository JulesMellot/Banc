// Editing the team's manifest. The rules mirror crates/banc-proto/src/manifest.rs:
// the server and the signing application check them again.
import type {
  Found,
  MachinePackages,
  Manifest,
  Os,
  Package,
  PackageBuild,
  PackageFile,
  PackageKind,
  PackageState,
  Place,
} from './api';
import { rulesFor } from './detect';
import type { MessageKey as Key } from './i18n';

export const SYSTEMS: Os[] = ['macos', 'windows', 'linux'];
export const ARCHES = ['x86_64', 'aarch64'];
export const PLACES: Place[] = ['ofx', 'lut', 'fusion_templates', 'scripts'];

const KINDS: Record<Os, PackageKind[]> = {
  macos: ['copy', 'font', 'pkg', 'manual'],
  windows: ['copy', 'font', 'msi', 'exe', 'manual'],
  linux: ['copy', 'font', 'deb', 'rpm', 'run', 'manual'],
};

/** The ways of installing a package on a system. */
export function kindsFor(os: Os): PackageKind[] {
  return KINDS[os];
}

export function takesArgs(kind: PackageKind): boolean {
  return kind === 'exe' || kind === 'run';
}

export function blankBuild(os: Os = 'macos'): PackageBuild {
  return {
    os,
    arch: null,
    kind: 'copy',
    file: null,
    place: 'ofx',
    args: [],
    instructions: null,
  };
}

export function blankPackage(): Package {
  return { id: '', version: '1.0', required: true, builds: [blankBuild()] };
}

const PLACE_OF_EXTENSION: Record<string, Place> = {
  cube: 'lut',
  '3dl': 'lut',
  dat: 'lut',
  ilut: 'lut',
  olut: 'lut',
  setting: 'fusion_templates',
  drfx: 'fusion_templates',
  py: 'scripts',
  lua: 'scripts',
};
const FONT_EXTENSIONS = ['ttf', 'otf', 'ttc'];
const INSTALLERS: Record<string, { os: Os; kind: PackageKind }> = {
  pkg: { os: 'macos', kind: 'pkg' },
  msi: { os: 'windows', kind: 'msi' },
  exe: { os: 'windows', kind: 'exe' },
  deb: { os: 'linux', kind: 'deb' },
  rpm: { os: 'linux', kind: 'rpm' },
  run: { os: 'linux', kind: 'run' },
};

/** An identifier for a file name, different from those already taken. */
export function packageId(name: string, taken: string[]): string {
  const base =
    name
      .replace(/\.[^.]*$/, '')
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 56)
      .replace(/-+$/, '') || 'paquet';
  let id = base;
  for (let number = 2; taken.includes(id); number += 1) {
    id = `${base}-${number}`;
  }
  return id;
}

/** A package ready to publish from an uploaded file: what the file is decides
 * where it goes. An archive of LUTs says so in its name, others are plugins. */
export function packageFromFile(stored: PackageFile, taken: string[]): Package {
  const extension = stored.name.split('.').pop()?.toLowerCase() ?? '';
  const file = { blake3: stored.blake3, size: stored.size, name: stored.name };
  const installer = INSTALLERS[extension];
  const builds = installer
    ? [{ ...blankBuild(installer.os), kind: installer.kind }]
    : SYSTEMS.map((os) => {
        if (FONT_EXTENSIONS.includes(extension)) {
          return { ...blankBuild(os), kind: 'font' as const };
        }
        const archiveOfLuts = extension === 'zip' && /lut/i.test(stored.name);
        const place = archiveOfLuts ? 'lut' : (PLACE_OF_EXTENSION[extension] ?? 'ofx');
        return { ...blankBuild(os), place };
      });
  return {
    id: packageId(stored.name, taken),
    version: '1.0',
    required: true,
    builds: builds.map((build) => tidyBuild({ ...build, file })),
  };
}

/** What an installer of Resolve is on each system, and how it stays silent.
 * Blackmagic Design documents none of these arguments: the admin can change
 * them, and signs them. */
const RESOLVE: Record<Os, { kind: PackageKind; args: string[] }> = {
  macos: { kind: 'pkg', args: [] },
  windows: { kind: 'exe', args: ['/i', '/q', '/noreboot'] },
  linux: { kind: 'run', args: ['-i', '-y'] },
};

/** Whether Banc knows how to install Resolve from such a file. */
export function mayInstallResolve(os: Os, name: string): boolean {
  const extensions = { macos: 'zip|dmg|pkg', windows: 'zip|exe|msi', linux: 'zip|run' }[os];
  return new RegExp(`.\\.(${extensions})$`, 'i').test(name);
}

/** The system and the version in the name of a file from Blackmagic Design,
 * `DaVinci_Resolve_Studio_21.1.2_Windows.zip`. */
export function readResolveName(name: string): { os: Os; version: string } | null {
  const found = /^DaVinci[_ ]Resolve[_ ].*?(\d+(?:\.\d+){1,2})[^_ ]*[_ ](Mac|Windows|Linux)/i.exec(
    name,
  );
  const os = { mac: 'macos', windows: 'windows', linux: 'linux' }[
    found?.[2]?.toLowerCase() ?? ''
  ] as Os | undefined;
  return found?.[1] && os && mayInstallResolve(os, name) ? { os, version: found[1] } : null;
}

/** One installer per system in the editor. One for a single architecture, made
 * elsewhere, is kept. */
export function installerOf(installers: PackageBuild[], os: Os): PackageBuild | undefined {
  return installers.find((build) => build.os === os && build.arch === null);
}

export function withInstaller(
  installers: PackageBuild[],
  os: Os,
  build: PackageBuild | null,
): PackageBuild[] {
  const others = installers.filter((other) => other.os !== os || other.arch !== null);
  return build ? [...others, build] : others;
}

export function resolveBuild(os: Os, stored: PackageFile): PackageBuild {
  const msi = /\.msi$/i.test(stored.name);
  const { kind, args } = msi ? { kind: 'msi' as const, args: [] } : RESOLVE[os];
  const file = { blake3: stored.blake3, size: stored.size, name: stored.name };
  return { ...blankBuild(os), kind, args: [...args], file, place: null };
}

/** Drops what the build's system and kind do not use. */
export function tidyBuild(build: PackageBuild): PackageBuild {
  const kind = kindsFor(build.os).includes(build.kind) ? build.kind : 'copy';
  const manual = kind === 'manual';
  return {
    ...build,
    kind,
    file: manual ? null : build.file,
    place: kind === 'copy' ? (build.place ?? 'ofx') : null,
    args: takesArgs(kind) ? build.args : [],
    instructions: manual ? (build.instructions ?? '') : null,
    detect: rulesFor(build.os, build.detect),
  };
}

/** Arguments typed on one line. */
export function parseArgs(text: string): string[] {
  return text.split(/\s+/).filter((arg) => arg.length > 0);
}

/** A file size, in the units people use. */
export function fileSize(bytes: number): string {
  const units = ['o', 'Ko', 'Mo', 'Go', 'To'];
  let value = bytes;
  let unit = 0;
  // "1 To" rather than "1 015 Go".
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  // Three figures are enough: "4,2 Go", "38 Go", "212 Go".
  const rounded = value.toFixed(unit === 0 || value >= 100 ? 0 : 1).replace(/\.0$/, '');
  return `${rounded.replace('.', ',')} ${units[unit]}`;
}

/** The packages shown as columns of the grid. */
export function gridColumns(manifest: Manifest | null): string[] {
  return manifest ? manifest.packages.map((item) => item.id) : [];
}

/** What a machine says about a package. `null`: nothing to show. */
export function gridCell(
  line: MachinePackages | undefined,
  id: string,
): { state: PackageState; error: string | null; found: Found | null } | null {
  const item = line?.report.packages.find((entry) => entry.id === id);
  return item ? { state: item.state, error: item.error, found: item.found ?? null } : null;
}

/** The text of a package's state. A package that someone else installed as asked says so. */
export function stateKey(state: PackageState, found: Found | null | undefined): Key {
  return state === 'installed' && found === 'right'
    ? 'package_found.right'
    : `package_state.${state}`;
}

/** What to add to the state, for a package that is there but not as asked. */
export function foundKey(found: Found | null | undefined): Key | null {
  return found === 'other_version' || found === 'unreadable' || found === 'partial'
    ? `package_found.${found}`
    : null;
}
