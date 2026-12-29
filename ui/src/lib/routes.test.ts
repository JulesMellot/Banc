import { describe, expect, it } from 'vitest';

import { hrefOf, routeOf, sectionOf, type Route } from './routes';

describe('the addresses of the web admin', () => {
  it('come back to the same page', () => {
    const routes: Route[] = [
      { page: 'home' },
      { page: 'files' },
      { page: 'archives' },
      { page: 'invite_nas' },
      { page: 'journal' },
      { page: 'nas' },
      { page: 'nas', depot: 3, project: 12, folder: 'Rushes/J01 & J02', sort: 'size', desc: true },
      { page: 'nas', project: 12, file: 'Audio/été #1 100%+.wav' },
      { page: 'nas', project: 12, versions: true },
      { page: 'nas', project: 12, version: 4 },
      { page: 'nas', search: 'a=b&c', absent: true },
      { page: 'project', id: 12 },
      { page: 'machine', id: 3 },
      { page: 'package', id: 'polices-equipe' },
      // Their names must not be taken for a page.
      { page: 'package', id: 'resolve' },
    ];
    for (const route of routes) {
      expect(routeOf(hrefOf(route))).toEqual(route);
    }
  });

  it('from before still lead to the page that took over', () => {
    expect(routeOf('#/postes')).toEqual({ page: 'team' });
    expect(routeOf('#/invitations')).toEqual({ page: 'team' });
    expect(routeOf('#/paquets')).toEqual({ page: 'software' });
    expect(routeOf('#/sauvegardes')).toEqual({ page: 'backups' });
    expect(routeOf('#/securite')).toEqual({ page: 'security' });
    expect(routeOf('#/diagnostics')).toEqual({ page: 'journal' });
  });

  it('lead to the first page when they mean nothing', () => {
    for (const hash of ['', '#', '#/', '#/rien', '#/projets/x', '#/projets/-1', '#/nasse']) {
      expect(routeOf(hash), hash).toEqual({ page: 'home' });
    }
  });

  it('of a file say nothing without its project', () => {
    expect(routeOf('#/nas?fichier=a.mov&dossier=Audio&nas=x')).toEqual({ page: 'nas' });
  });

  it('belong to an entry of the menu', () => {
    expect(sectionOf({ page: 'home' })).toBe('home');
    expect(sectionOf({ page: 'files' })).toBe('home');
    expect(sectionOf({ page: 'project', id: 1 })).toBe('projects');
    expect(sectionOf({ page: 'nas', project: 1 })).toBe('nas');
    expect(sectionOf({ page: 'past' })).toBe('team');
    expect(sectionOf({ page: 'package', id: 'a' })).toBe('software');
    expect(sectionOf({ page: 'journal' })).toBe('settings');
  });
});
