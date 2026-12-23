// The rules that recognise a package someone else installed. They mirror
// crates/banc-proto/src/detect.rs: the server and the signing application check them again.
import type { DetectRule, Os, Package } from './api';
import type { MessageKey } from './i18n';

export type RuleType = DetectRule['type'];

export const MAX_RULES = 8;
const MAX_PATH = 400;
const MAX_VERSION = 64;

const TYPES: Record<Os, RuleType[]> = {
  macos: ['ofx_bundle', 'bundle_version', 'font', 'file_exists'],
  windows: ['registry', 'ofx_bundle', 'font', 'file_exists'],
  linux: ['ofx_bundle', 'font', 'file_exists'],
};

/** The rules an agent can follow on a system. */
export function ruleTypes(os: Os): RuleType[] {
  return TYPES[os];
}

/** Drops the rules that do not exist on this system. */
export function rulesFor(os: Os, rules: DetectRule[] | undefined): DetectRule[] {
  return (rules ?? []).filter((rule) => TYPES[os].includes(rule.type));
}

/** An empty rule, for the version of the package. */
export function blankRule(type: RuleType, version: string): DetectRule {
  switch (type) {
    case 'file_exists':
      return { type, path: '' };
    case 'bundle_version':
      return { type, path: '', version };
    case 'registry':
      return { type, key: '', value: 'DisplayVersion', version };
    case 'ofx_bundle':
      return { type, name: '', version: null };
    case 'font':
      return { type, name: '' };
  }
}

/** A new version of the package goes to the rules that asked for the previous one:
 * otherwise an old plugin would still pass for the right one. */
export function followVersion(item: Package, version: string): void {
  for (const rule of item.builds.flatMap((build) => build.detect ?? [])) {
    if ('version' in rule && rule.version === item.version) {
      rule.version = version;
    }
  }
  item.version = version;
}

/** A path as people paste it: Windows copies it between quotes. */
export function cleanPath(text: string): string {
  return text
    .trim()
    .replace(/^"(.*)"$/, '$1')
    .replace(/(.)[\\/]+$/, '$1');
}

/** A key as the registry editor copies it. */
export function cleanKey(text: string): string {
  return text
    .trim()
    .replace(/^(Computer|Ordinateur)\\/i, '')
    .replace(/^(HKEY_LOCAL_MACHINE|HKLM)\\/i, '')
    .replace(/\\+$/, '');
}

const bytes = (text: string) => new TextEncoder().encode(text).length;
const hasControl = (text: string) =>
  [...text].some((c) => c < ' ' || (c >= '\u007f' && c <= '\u009f'));
const isText = (text: string) =>
  text.trim() !== '' && bytes(text) <= MAX_VERSION && !hasControl(text);

function isPath(os: Os, path: string): boolean {
  const windows = os === 'windows';
  const root = windows ? /^[A-Za-z]:\\/ : /^\//;
  if (bytes(path) > MAX_PATH || !root.test(path) || hasControl(path)) {
    return false;
  }
  const names = path.replace(root, '').split(windows ? '\\' : '/');
  return names.every(
    (name) =>
      !['', '.', '..'].includes(name) &&
      !(windows && (/[:*?"<>|/]/.test(name) || /[. ]$/.test(name))),
  );
}

function isKey(key: string): boolean {
  const names = key.split('\\');
  return (
    bytes(key) <= MAX_PATH &&
    !hasControl(key) &&
    names.length > 1 &&
    names[0]?.toUpperCase() === 'SOFTWARE' &&
    names.every((name) => name !== '')
  );
}

function isFileName(name: string): boolean {
  return (
    bytes(name) <= 128 &&
    !name.startsWith('.') &&
    !/[/\\:*?"<>|]/.test(name) &&
    !/[. ]$/.test(name) &&
    !hasControl(name)
  );
}

/** What is wrong with a rule, as the key of its message. */
export function ruleProblem(os: Os, rule: DetectRule): MessageKey | null {
  if ('path' in rule && !isPath(os, rule.path)) {
    return `detect.bad_path.${os === 'windows' ? 'windows' : 'unix'}`;
  }
  if (rule.type === 'registry' && !isKey(rule.key)) {
    return 'detect.bad_key';
  }
  if (rule.type === 'registry' && !isText(rule.value)) {
    return 'detect.bad_value';
  }
  if (
    rule.type === 'ofx_bundle' &&
    !(isFileName(rule.name) && /.\.ofx\.bundle$/i.test(rule.name))
  ) {
    return 'detect.bad_ofx';
  }
  if (rule.type === 'font' && !(isFileName(rule.name) && /.\.(ttf|otf|ttc)$/i.test(rule.name))) {
    return 'detect.bad_font';
  }
  if ('version' in rule && rule.version !== null && !isText(rule.version)) {
    return 'detect.bad_version';
  }
  return null;
}

/** The packages whose rules cannot be saved, by position. */
export function packagesToFix(packages: Package[]): number[] {
  return packages.flatMap((item, index) =>
    item.builds.some((build) => (build.detect ?? []).some((rule) => ruleProblem(build.os, rule)))
      ? [index]
      : [],
  );
}

/** One rule in words: the key of the sentence, and what goes in it. */
export function ruleText(rule: DetectRule): { key: MessageKey; values: Record<string, string> } {
  const { type, ...fields } = rule;
  const anyVersion = 'version' in rule && rule.version === null;
  const values = Object.fromEntries(
    Object.entries(fields).map(([name, value]) => [name, value ?? '']),
  );
  const key =
    type === 'ofx_bundle' && anyVersion
      ? ('detect.says.ofx_bundle_any' as const)
      : (`detect.says.${type}` as const);
  return { key, values };
}
