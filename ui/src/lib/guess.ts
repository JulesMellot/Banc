// What a file sent by the admin is, from its name and the names inside. What
// is not certain stays `null`: the page asks, and nothing is published before
// the answer.
import type { Os, Package, PackageBuild, PackageFile, PackageKind, Place } from './api';
import { followVersion } from './detect';
import { blankBuild, packageId, SYSTEMS, tidyBuild } from './manifest';

/** What Banc puts in place by itself, without an installer. */
export type Content = Place | 'font';
export const CONTENTS: Content[] = ['ofx', 'font', 'lut', 'fusion_templates', 'scripts'];

export interface Guess {
  id: string;
  version: string | null;
  /** `null`: several things at once, or nothing known. */
  content: Content | null;
  systems: Os[] | null;
  /** The file is an installer, for one system. */
  installer: { os: Os; kind: PackageKind } | null;
  /** An installer is packed in the archive: Banc would only unpack it. */
  packed: boolean;
}

/** What the page still has to ask about a file. */
export interface Answers {
  id: string;
  version: string;
  content: Content | null;
  systems: Os[];
}

const CONTENT_OF: Record<string, Content> = {
  cube: 'lut',
  '3dl': 'lut',
  dat: 'lut',
  ilut: 'lut',
  olut: 'lut',
  dctl: 'lut',
  setting: 'fusion_templates',
  drfx: 'fusion_templates',
  py: 'scripts',
  lua: 'scripts',
  ttf: 'font',
  otf: 'font',
  ttc: 'font',
};
const INSTALLERS: Record<string, { os: Os; kind: PackageKind }> = {
  pkg: { os: 'macos', kind: 'pkg' },
  msi: { os: 'windows', kind: 'msi' },
  exe: { os: 'windows', kind: 'exe' },
  deb: { os: 'linux', kind: 'deb' },
  rpm: { os: 'linux', kind: 'rpm' },
  run: { os: 'linux', kind: 'run' },
};
/** The folder of an OFX plugin for each system (the OFX standard). */
const OFX_FOLDERS: [Os, RegExp][] = [
  ['macos', /\.ofx\.bundle\/contents\/macos/i],
  ['windows', /\.ofx\.bundle\/contents\/win(32|64|-arm64)/i],
  ['linux', /\.ofx\.bundle\/contents\/linux/i],
];
const SYSTEM_WORDS: [Os, RegExp][] = [
  ['macos', /(?<![a-z])(mac|macos|osx|darwin)(?![a-z])/i],
  ['windows', /(?<![a-z])(win|windows)(32|64)?(?![a-z])/i],
  ['linux', /(?<![a-z])linux(?![a-z])/i],
];

const extensionOf = (name: string) => /\.([^./]+)$/.exec(name)?.[1]?.toLowerCase() ?? '';

/** "Glow_v3.zip": 3. "Titres-1.3.zip": 1.3. Two numbers that could both be the
 * version, such as "Glow 2.1 for Resolve 18.6": nobody knows. */
export function versionIn(name: string): string | null {
  const text = name.replace(/\.(3dl|[a-z]\w*)$/i, '');
  const dotted = [...text.matchAll(/(?<![\w.])v?(\d{1,4}(?:\.\d{1,5}){1,3})(?![\w.])/gi)];
  const spaced = [...text.matchAll(/(?<=_)v?(\d{1,4}(?:\.\d{1,5}){1,3})(?=_|$)/gi)];
  const named = [...text.matchAll(/(?<![a-z0-9])v(\d{1,4})(?![\w.])/gi)];
  const all = [...dotted, ...spaced];
  const found = new Set((all.length > 0 ? all : named).map((match) => match[1]!));
  return found.size === 1 ? [...found][0]! : null;
}

/** The name of the software, without its version and its system. */
export function nameIn(file: string): string {
  const version = versionIn(file);
  const extension = /\.[^.]*$/.exec(file)?.[0] ?? '';
  let name = file.slice(0, file.length - extension.length);
  if (version !== null) {
    name = name.replace(new RegExp(`v?${version.replaceAll('.', '\\.')}`, 'i'), ' ');
  }
  for (const [, word] of SYSTEM_WORDS) {
    name = name.replace(word, ' ');
  }
  name = name.replace(/(?<![a-z0-9])(x64|x86[_-]64|amd64|arm64|aarch64)(?![a-z0-9])/i, ' ');
  return /[a-z0-9]/i.test(name) ? name + extension : file;
}

function systemsIn(name: string): Os[] | null {
  const found = SYSTEM_WORDS.filter(([, word]) => word.test(name)).map(([os]) => os);
  return found.length > 0 ? found : null;
}

/** What macOS adds to the archives it makes, and what is only read. */
const isNoise = (name: string) => name.endsWith('/') || /(^|\/)(__MACOSX|\.[^/]*)(\/|$)/.test(name);

function contentOfName(name: string): Content | null {
  const words: [Content, RegExp][] = [
    ['ofx', /(?<![a-z])ofx(?![a-z])/i],
    ['lut', /(?<![a-z])luts?(?![a-z])/i],
    ['font', /(?<![a-z])(fonts?|polices?)(?![a-z])/i],
  ];
  const found = words.filter(([, word]) => word.test(name));
  return found.length === 1 ? found[0]![0] : null;
}

/** `inside`: the names in the archive. `null`: it could not be read. */
function contentOfArchive(
  name: string,
  inside: string[] | null,
): Pick<Guess, 'content' | 'systems' | 'packed'> {
  if (inside === null) {
    const content = contentOfName(name);
    const systems = content === null || content === 'ofx' ? systemsIn(name) : SYSTEMS;
    return { content, systems, packed: false };
  }
  const files = inside.map((path) => path.replaceAll('\\', '/')).filter((path) => !isNoise(path));
  const isPlugin = (path: string) => /\.ofx\.bundle\//i.test(path);
  const others = files.filter((path) => !isPlugin(path));
  const kinds = new Set(
    others.map((path) => CONTENT_OF[extensionOf(path)]).filter((kind) => kind !== undefined),
  );
  const packed = others.some((path) => extensionOf(path) in INSTALLERS || /\.dmg$/i.test(path));
  if (others.length < files.length) {
    const systems = OFX_FOLDERS.filter(([, folder]) => files.some((path) => folder.test(path)));
    return {
      content: kinds.size === 0 && !packed ? 'ofx' : null,
      systems: systems.length > 0 ? systems.map(([os]) => os) : null,
      packed,
    };
  }
  const content = kinds.size === 1 && !packed ? [...kinds][0]! : null;
  return { content, systems: content === null ? null : SYSTEMS, packed };
}

export function guess(name: string, inside: string[] | null = null): Guess {
  const extension = extensionOf(name);
  const known = { id: packageId(nameIn(name), []), version: versionIn(name) };
  const installer = INSTALLERS[extension];
  if (installer) {
    return { ...known, content: null, systems: [installer.os], installer, packed: false };
  }
  if (extension === 'zip') {
    return { ...known, installer: null, ...contentOfArchive(name, inside) };
  }
  const content = CONTENT_OF[extension] ?? null;
  const systems = content === null ? null : SYSTEMS;
  return { ...known, content, systems, installer: null, packed: false };
}

/** Whether nothing is left to ask. */
export function isComplete(found: Guess, taken: string[]): boolean {
  return (
    found.version !== null &&
    found.systems !== null &&
    (found.content !== null || found.installer !== null) &&
    !found.packed &&
    !taken.includes(found.id)
  );
}

/** Where the form starts. What is not known stays empty. */
export function firstAnswers(found: Guess): Answers {
  return {
    id: found.id,
    version: found.version ?? '',
    content: found.content,
    systems: [...(found.systems ?? [])],
  };
}

/** The variants for a file, or `null` while an answer is missing. */
export function buildsFor(
  stored: PackageFile,
  found: Guess,
  answers: Answers,
): PackageBuild[] | null {
  const file = { blake3: stored.blake3, size: stored.size, name: stored.name };
  if (found.installer) {
    const { os, kind } = found.installer;
    return [tidyBuild({ ...blankBuild(os), kind, file })];
  }
  const { content, systems } = answers;
  if (content === null || systems.length === 0) {
    return null;
  }
  const what =
    content === 'font' ? { kind: 'font' as const } : { kind: 'copy' as const, place: content };
  return SYSTEMS.filter((os) => systems.includes(os)).map((os) =>
    tidyBuild({ ...blankBuild(os), ...what, file }),
  );
}

export function packageOf(answers: Answers, builds: PackageBuild[], taken: string[]): Package {
  // The extension is dropped by `packageId`.
  const id = packageId(`${answers.id}.x`, taken);
  return { id, version: answers.version.trim(), required: true, builds };
}

/** A new version of a package, or the same one for one more system. The
 * settings of its variants stay: arguments, architecture, rules. */
export function putInto(item: Package, builds: PackageBuild[], version: string): Package {
  const next = structuredClone(item);
  followVersion(next, version.trim());
  for (const build of builds) {
    const same = next.builds.filter((one) => one.os === build.os);
    if (same.length === 1 && same[0]!.kind === build.kind) {
      same[0]!.file = build.file;
    } else if (same.length === 0) {
      next.builds.push(build);
    } else {
      // Another way of installing it: the previous variants no longer serve.
      next.builds = [...next.builds.filter((one) => one.os !== build.os), build];
    }
  }
  return next;
}
