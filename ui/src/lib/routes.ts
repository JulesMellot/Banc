// The addresses of the web admin, after the `#`: reload and back work, and the
// addresses from before the five pages still lead somewhere.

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
  package_new: '#/logiciels/nouveau',
  settings: '#/reglages',
  backups: '#/reglages/sauvegardes',
  notifications: '#/reglages/notifications',
  security: '#/reglages/connexion',
  journal: '#/reglages/journal',
} as const;

export type PlainPage = keyof typeof PLAIN;

export type Route =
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

export const SECTIONS = ['home', 'projects', 'team', 'software', 'settings'] as const;
export type Section = (typeof SECTIONS)[number];

export function hrefOf(route: Route): string {
  switch (route.page) {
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
  const [, first] = hrefOf(route).split('/');
  const of: Record<string, Section> = {
    projets: 'projects',
    equipe: 'team',
    logiciels: 'software',
    reglages: 'settings',
  };
  return of[first ?? ''] ?? 'home';
}
