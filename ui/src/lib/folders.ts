// The folders of a project, as `banc_proto::folders` names them: nothing else
// in the interface writes one. `crates/banc-proto/tests/folders.json` holds
// both sides to the same answers.
import type { FileClass } from './agent';

/** The names of the folders. A project keeps those it was created with.
 * Absent: `classic`, the only ones that an older Banc knows. */
export type Layout = 'classic' | 'numbered';
export type ProjectFolder = 'rushes' | 'audio' | 'graphics' | 'media' | 'exports';

export const FOLDERS: Record<Layout, Record<ProjectFolder, string>> = {
  classic: {
    rushes: 'Rushes',
    audio: 'Audio',
    graphics: 'Graphics',
    media: 'Media',
    exports: 'Exports',
  },
  numbered: {
    rushes: '01_RUSHES',
    audio: '02_AUDIO',
    graphics: '03_GRAPHICS',
    media: '04_VIDEOS',
    exports: '05_EXPORTS',
  },
};

/** What to ask the server for: every spelling of the exports has it. */
export const EXPORT_SEARCH = 'export';

export const foldersOf = (project: { layout?: Layout }): Record<ProjectFolder, string> =>
  FOLDERS[project.layout ?? 'classic'];

/** `01_RUSH`, `Rushes` or `rush` for the stem `rush`. */
const isNear = (name: string, stem: string): boolean =>
  new RegExp(`^\\d*[ _-]*${stem}(s|es)?$`, 'i').test(name);

function isFolder(layout: Layout, name: string, folder: 'rushes' | 'exports'): boolean {
  return (
    name.toLowerCase() === FOLDERS[layout][folder].toLowerCase() ||
    (layout === 'numbered' && isNear(name, folder === 'rushes' ? 'rush' : 'export'))
  );
}

export function classOf(layout: Layout, path: string): FileClass {
  const [first, ...rest] = path.split('/').slice(0, -1);
  if (first === undefined) {
    return 'media';
  }
  if (isFolder(layout, first, 'rushes')) {
    return rest.some((folder) => folder.toLowerCase() === 'proxy') ? 'proxy' : 'original';
  }
  return isFolder(layout, first, 'exports') ? 'export' : 'media';
}

/** A folder at the top of the project that looks like the one of the exports,
 * and is not: its files are media for the whole team. */
export const isNearExports = (layout: Layout, folder: string): boolean =>
  isNear(folder, 'export') && !isFolder(layout, folder, 'exports');

/** Where a file was probably meant to go. */
export function misplacedExport(layout: Layout, path: string): string | null {
  const [first = '', ...rest] = path.split('/');
  return rest.length > 0 && isNearExports(layout, first)
    ? [FOLDERS[layout].exports, ...rest].join('/')
    : null;
}

/** The path of an export without the folder of the exports. */
export const exportName = (path: string): string => path.slice(path.indexOf('/') + 1);

/** Whether a folder holds sounds, whatever the names of the project. */
export function isSound(folder: string): boolean {
  const first = folder.split('/')[0]?.toLowerCase();
  return Object.values(FOLDERS).some((names) => names.audio.toLowerCase() === first);
}

/** Where a rush was put: `null` out of the days of the shoot. */
export interface Place {
  day: number;
  /** `null`: right under the day. */
  camera: string | null;
  card: string | null;
  /** Of the card, or else of what is known. */
  folder: string;
}

export function placeOf(layout: Layout, path: string): Place | null {
  const [first = '', ...rest] = path.split('/').slice(0, -1);
  const day = Number(/^d(\d{1,3})$/i.exec(rest[0] ?? '')?.[1] ?? NaN);
  if (first.toLowerCase() !== FOLDERS[layout].rushes.toLowerCase() || Number.isNaN(day)) {
    return null;
  }
  const start = layout === 'classic' ? /^cam(.+)$/i : /^cam_(.+)$/i;
  const camera = start.exec(rest[1] ?? '')?.[1]?.toUpperCase() ?? null;
  const at = (depth: number) => [first, ...rest.slice(0, depth)].join('/');
  const card = camera === null ? null : cardNumber(at(3));
  return { day, camera, card, folder: at(camera === null ? 1 : card === null ? 2 : 3) };
}

/** `02` for the folder `CamA/Carte02` or `CAM_A/CARD_02`. */
export const cardNumber = (folder: string): string | null =>
  /\/(?:Carte|CARD_)(\d+)$/i.exec(folder)?.[1] ?? null;
