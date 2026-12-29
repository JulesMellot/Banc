import { locale } from './i18n/current.svelte';
// What the pages of the NAS say, and in which order.
import type {
  Depot,
  DepotDetail,
  DepotEntry,
  DepotExpected,
  DepotPage,
  DepotProject,
  DepotSpace,
  DepotState,
  DepotTotals,
  DepotUse,
  MachineSafety,
} from './api';
import { isNearExports, type Layout } from './folders';
import { t, type MessageKey } from './i18n';
import { fileSize } from './manifest';
import type { NasRoute, Sort } from './routes';
import { whenText } from './when';

export interface Line {
  text: string;
  tone: '' | 'muted' | 'warn' | 'bad';
}

/** The folder of this page, or in it, that looks like the one of the exports
 * and is not: its files cannot be shared. */
export function nearExports(
  project: { layout?: Layout } | undefined,
  folder: string,
  entries: DepotEntry[],
): string | null {
  if (project === undefined) {
    return null;
  }
  const layout = project.layout ?? 'classic';
  const seen =
    folder === ''
      ? entries.flatMap((entry) => (entry.kind === 'folder' ? [entry.name] : []))
      : [folder.split('/')[0] ?? ''];
  return seen.find((name) => isNearExports(layout, name)) ?? null;
}

/** The NAS of the address, or the first one. `null`: not in the team any more. */
export function chosen(depots: Depot[], route: NasRoute): Depot | null {
  return route.depot === undefined
    ? (depots[0] ?? null)
    : (depots.find((depot) => depot.id === route.depot) ?? null);
}

/** What to say of a NAS that is not connected: its files are only a memory. */
export function memory(depot: Depot, now: number): string | null {
  if (depot.connected) {
    return null;
  }
  return depot.last_seen_at === null
    ? t('nas.offline_never')
    : t('nas.offline_help', { when: whenText(depot.last_seen_at, now) });
}

export const absentCount = (expected: DepotExpected): number =>
  expected.coming + expected.waiting + expected.missing + expected.damaged;

/** Why files are absent, the worst first. */
export function absences(expected: DepotExpected, connected: boolean): Line[] {
  const lines: [number, MessageKey, Line['tone']][] = [
    [expected.missing, 'nas.absent.missing', 'bad'],
    [expected.damaged, 'nas.absent.damaged', 'bad'],
    [expected.waiting, connected ? 'nas.absent.waiting' : 'nas.absent.waiting_nas', 'warn'],
    [expected.coming, 'nas.absent.coming', ''],
  ];
  return lines.filter(([n]) => n > 0).map(([n, key, tone]) => ({ text: t(key, { n }), tone }));
}

/** When nothing is absent. A NAS that is off promises nothing. */
export function completeness(expected: DepotExpected, depot: Depot): Line {
  if (expected.files === 0) {
    return { text: t('nas.nothing'), tone: 'muted' };
  }
  if (!depot.connected) {
    return { text: t('nas.complete_then'), tone: 'muted' };
  }
  return expected.unsure > 0
    ? { text: t('nas.unsure', { n: expected.unsure }), tone: 'warn' }
    : { text: t('nas.complete'), tone: '' };
}

/** What a folder or a project lacks. `null`: nothing to say. */
export function lack(totals: Pick<DepotTotals, 'absent' | 'unsure'>, depot: Depot): Line | null {
  if (totals.absent > 0) {
    return { text: t('nas.absent_in', { n: totals.absent }), tone: 'warn' };
  }
  // On a silent NAS nothing is sure: the top of the page says it once.
  return totals.unsure > 0 && !depot.silent
    ? { text: t('nas.unsure_in', { n: totals.unsure }), tone: 'warn' }
    : null;
}

/** A file in a list. `null`: it is there, which needs no word. */
export function stateLine(state: DepotState, depot: Depot): Line | null {
  switch (state) {
    case 'held':
      return null;
    case 'unsure':
      return depot.silent ? null : { text: t('safety.standing.unsure'), tone: 'warn' };
    case 'coming':
      return { text: t('nas.state.coming'), tone: 'muted' };
    case 'waiting':
      return {
        text: t(depot.connected ? 'nas.state.waiting' : 'nas.state.waiting_nas'),
        tone: 'warn',
      };
    case 'missing':
    case 'damaged':
      return { text: t(`safety.standing.${state}`), tone: 'bad' };
  }
}

/** The same on the page of the file, in a sentence. */
export function stateSays(state: DepotState, depot: Depot, now: number): Line {
  if (state === 'held') {
    return depot.connected
      ? { text: t('nas.says.held'), tone: '' }
      : { text: t('nas.says.held_then', { when: whenText(depot.last_seen_at, now) }), tone: '' };
  }
  const tone =
    state === 'coming' ? '' : state === 'missing' || state === 'damaged' ? 'bad' : 'warn';
  const away = state === 'waiting' && !depot.connected;
  return { text: t(away ? 'nas.says.waiting_nas' : `nas.says.${state}`), tone };
}

/** What this NAS is the only one to have, as the first page says it. */
export function onlyHere(state: MachineSafety | undefined): Line[] {
  const lines: [number, MessageKey, Line['tone']][] = [
    [state?.alone ?? 0, 'nas.alone', 'bad'],
    [state?.offloaded ?? 0, 'nas.offloaded', 'muted'],
  ];
  return lines.filter(([n]) => n > 0).map(([n, key, tone]) => ({ text: t(key, { n }), tone }));
}

/** The same for one file. `null`: it is elsewhere too, or the NAS is enough for it. */
export function onlyCopy(
  detail: Pick<DepotDetail, 'standing' | 'holders'>,
  depot: Depot,
): Line | null {
  if (!detail.holders.some((holder) => holder.id === depot.id)) {
    return null;
  }
  switch (detail.standing) {
    case 'alone':
      return { text: t('nas.says.alone'), tone: 'bad' };
    case 'offloaded':
      return { text: t('nas.says.offloaded'), tone: 'muted' };
    default:
      return null;
  }
}

const USES: DepotUse[] = ['original', 'proxy', 'export', 'media', 'version', 'past'];

/** Who a part of the disk belongs to: the projects, the rest of Banc, others. */
export type Owner = 'projects' | 'banc' | 'elsewhere';
export interface Slice {
  what: DepotUse | 'shared' | 'unused' | 'backups' | 'elsewhere';
  owner: Owner;
  bytes: number;
}

/** What takes the space, in a fixed order. What takes none is left out. */
export function slices(space: DepotSpace): Slice[] {
  const used = USES.map((what): Slice => {
    const bytes = space.projects.reduce((sum, project) => sum + (project.bytes[what] ?? 0), 0);
    return { what, owner: 'projects', bytes };
  });
  return [
    ...used,
    { what: 'shared', owner: 'projects', bytes: space.shared } as const,
    { what: 'unused', owner: 'banc', bytes: space.unused } as const,
    { what: 'backups', owner: 'banc', bytes: space.backups } as const,
    { what: 'elsewhere', owner: 'elsewhere', bytes: space.elsewhere ?? 0 } as const,
  ].filter((slice) => slice.bytes > 0);
}

export function owned(all: Slice[], owner: Owner): number {
  return all.reduce((sum, slice) => sum + (slice.owner === owner ? slice.bytes : 0), 0);
}

export const projectBytes = (project: DepotProject): number =>
  Object.values(project.bytes).reduce((sum, bytes) => sum + bytes, 0);

/** The projects that take the most first. */
export const bySize = (projects: DepotProject[]): DepotProject[] =>
  [...projects].sort((a, b) => projectBytes(b) - projectBytes(a));

/** "Rushes 1,2 To, proxys 60 Go", the largest first. */
export function usesText(project: DepotProject): string {
  return USES.filter((use) => (project.bytes[use] ?? 0) > 0)
    .sort((a, b) => (project.bytes[b] ?? 0) - (project.bytes[a] ?? 0))
    .map((use, index) => {
      const name = t(`nas.use.${use}`);
      const shown = index === 0 ? name : name.charAt(0).toLocaleLowerCase(locale()) + name.slice(1);
      return t('nas.use_line', {
        use: shown,
        size: fileSize(project.bytes[use] ?? 0).replace(' ', '\u00a0'),
      });
    })
    .join(', ');
}

/** The names of a path, each with the folder that it leads to. */
export function crumbs(folder: string): { name: string; folder: string }[] {
  const names = folder === '' ? [] : folder.split('/');
  return names.map((name, index) => ({ name, folder: names.slice(0, index + 1).join('/') }));
}

export function split(path: string): { folder: string; name: string } {
  const at = path.lastIndexOf('/');
  return { folder: at < 0 ? '' : path.slice(0, at), name: path.slice(at + 1) };
}

/** Everything below, in one list, instead of a folder. */
export const isFlat = (route: NasRoute): boolean =>
  Boolean(route.search) || route.absent === true || route.project === undefined;

/** Names go up, the sizes and the dates start with the most useful. */
export const firstWay = (sort: Sort): boolean => sort !== 'name';

/** The versions of a project come from the last one. */
export function orderOf(route: NasRoute): { sort: Sort; desc: boolean } {
  if (route.sort === undefined) {
    return route.versions ? { sort: 'name', desc: true } : { sort: 'name', desc: false };
  }
  return { sort: route.sort, desc: route.desc === true };
}

/** The same list in another order. The same column again: the other way. */
export function sorted(route: NasRoute, sort: Sort, desc?: boolean): NasRoute {
  const now = orderOf(route);
  const turned = desc ?? (now.sort === sort ? !now.desc : firstWay(sort));
  const next: NasRoute = { ...route, sort };
  delete next.desc;
  if (turned) {
    next.desc = true;
  }
  return next;
}

/** What the server is asked for. */
export function filesQuery(route: NasRoute, after: string | null): URLSearchParams {
  const { sort, desc } = orderOf(route);
  const query = new URLSearchParams({ sort, desc: String(desc) });
  if (route.project !== undefined) query.set('project', String(route.project));
  if (route.folder) query.set('folder', route.folder);
  if (route.versions) query.set('versions', 'true');
  if (route.search) query.set('search', route.search);
  if (route.absent) query.set('absent', 'true');
  if (after !== null) query.set('after', after);
  return query;
}

/** The next page after the ones already there, which keep the first totals. */
export function joined(before: DepotPage, next: DepotPage): DepotPage {
  return { ...before, entries: [...before.entries, ...next.entries], next: next.next };
}

export function fileQuery(route: NasRoute): URLSearchParams {
  const query = new URLSearchParams({ project: String(route.project) });
  if (route.file === undefined) {
    query.set('version', String(route.version));
  } else {
    query.set('path', route.file);
  }
  return query;
}
