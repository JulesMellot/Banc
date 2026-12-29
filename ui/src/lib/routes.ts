// The addresses of the web admin, after the `#`: reload and back work, and the
// addresses from before these pages still lead somewhere.

const PLAIN = {
  home: '#/',
  files: '#/fichiers',
  projects: '#/projets',
  archives: '#/projets/archives',
  templates: '#/projets/modeles',
  team: '#/equipe',
  invite: '#/equipe/inviter',
  invite_nas: '#/equipe/inviter-le-nas',
  past: '#/equipe/avant',
  software: '#/logiciels',
  resolve: '#/logiciels/resolve',
  switchover: '#/logiciels/changement-de-version',
  stored: '#/logiciels/fichiers',
  copies: '#/logiciels/copie-automatique',
  offload: '#/logiciels/projets-archives',
  package_new: '#/logiciels/nouveau',
  settings: '#/reglages',
  backups: '#/reglages/sauvegardes',
  notifications: '#/reglages/notifications',
  security: '#/reglages/connexion',
  journal: '#/reglages/journal',
} as const;

export type PlainPage = keyof typeof PLAIN;

/** The files of a NAS. Without a project nor a search, the NAS itself. */
export interface NasRoute {
  page: 'nas';
  /** Only where there are several. */
  depot?: number;
  project?: number;
  folder?: string;
  /** The list of the versions of the project. */
  versions?: true;
  /** One file, by its whole path, or one version. */
  file?: string;
  version?: number;
  search?: string;
  absent?: true;
  sort?: Sort;
  desc?: true;
}
export type Sort = 'name' | 'size' | 'date';

export type Route =
  | NasRoute
  | { page: PlainPage }
  | { page: 'project'; id: number }
  | { page: 'machine'; id: number }
  | { page: 'package'; id: string };

const BEFORE: Record<string, PlainPage> = {
  '#/postes': 'team',
  '#/invitations': 'team',
  '#/paquets': 'software',
  '#/sauvegardes': 'backups',
  '#/notifications': 'notifications',
  '#/securite': 'security',
  '#/diagnostics': 'journal',
};

export const SECTIONS = ['home', 'projects', 'nas', 'team', 'software', 'settings'] as const;
export type Section = (typeof SECTIONS)[number];

function nasHref(route: NasRoute): string {
  const query = new URLSearchParams();
  const say = (name: string, value: string | number | undefined) => {
    if (value !== undefined && value !== '') {
      query.set(name, String(value));
    }
  };
  say('nas', route.depot);
  say('projet', route.project);
  say('dossier', route.folder);
  say('versions', route.versions && 1);
  say('fichier', route.file);
  say('version', route.version);
  say('cherche', route.search);
  say('absents', route.absent && 1);
  say('tri', route.sort);
  say('inverse', route.desc && 1);
  const text = query.toString();
  // Readable, and as valid after a `#`.
  return text === '' ? '#/nas' : `#/nas?${text.replaceAll('%2F', '/')}`;
}

function nasRoute(text: string): NasRoute {
  const query = new URLSearchParams(text);
  const route: NasRoute = { page: 'nas' };
  const number = (name: string) => {
    const value = query.get(name) ?? '';
    return /^\d{1,15}$/.test(value) ? Number(value) : undefined;
  };
  const [depot, project, version] = [number('nas'), number('projet'), number('version')];
  const [folder, file, search] = [query.get('dossier'), query.get('fichier'), query.get('cherche')];
  const sort = (['name', 'size', 'date'] as const).find((one) => one === query.get('tri'));
  if (depot !== undefined) route.depot = depot;
  if (project !== undefined) {
    route.project = project;
    if (folder) route.folder = folder;
    if (query.has('versions')) route.versions = true;
    if (file) route.file = file;
    if (version !== undefined) route.version = version;
  }
  if (search) route.search = search;
  if (query.has('absents')) route.absent = true;
  if (sort) route.sort = sort;
  if (query.has('inverse')) route.desc = true;
  return route;
}

export function hrefOf(route: Route): string {
  switch (route.page) {
    case 'nas':
      return nasHref(route);
    case 'project':
      return `#/projets/${route.id}`;
    case 'machine':
      return `#/equipe/machine/${route.id}`;
    case 'package':
      return `#/logiciels/logiciel/${encodeURIComponent(route.id)}`;
    default:
      return PLAIN[route.page];
  }
}

/** An address that means nothing leads to the first page. */
export function routeOf(hash: string): Route {
  const plain = (Object.keys(PLAIN) as PlainPage[]).find((page) => PLAIN[page] === hash);
  if (plain) {
    return { page: plain };
  }
  const [, nas] = /^#\/nas(?:\?(.*))?$/.exec(hash) ?? [];
  if (nas !== undefined || hash === '#/nas') {
    return nasRoute(nas ?? '');
  }
  const [, kind, id] = /^#\/(projets|equipe\/machine)\/(\d{1,15})$/.exec(hash) ?? [];
  if (id !== undefined) {
    return { page: kind === 'projets' ? 'project' : 'machine', id: Number(id) };
  }
  const [, name] = /^#\/logiciels\/logiciel\/([a-z0-9-]+)$/.exec(hash) ?? [];
  if (name !== undefined) {
    return { page: 'package', id: name };
  }
  return { page: BEFORE[hash] ?? 'home' };
}

/** The entry of the menu a page belongs to. */
export function sectionOf(route: Route): Section {
  if (route.page === 'nas') {
    return 'nas';
  }
  const [, first] = hrefOf(route).split('/');
  const of: Record<string, Section> = {
    projets: 'projects',
    equipe: 'team',
    logiciels: 'software',
    reglages: 'settings',
  };
  return of[first ?? ''] ?? 'home';
}
