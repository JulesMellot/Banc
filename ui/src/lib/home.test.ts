import { describe, expect, it } from 'vitest';

import type { BackupStatus, CopyCounts, InviteRow, Machine, MachinePackages, Safety } from './api';
import {
  backupLine,
  chosen,
  copiesOf,
  firstSteps,
  headline,
  isInvited,
  presenceOf,
  toDo,
  troubles,
} from './home';
import { t } from './i18n';
import { attention, type Attention, type Verdict } from './overview';

const NOW = 1_800_000_000;

function machine(id: number, change: Partial<Machine> = {}): Machine {
  return {
    id,
    name: `Poste ${id}`,
    public_key: `key${id}`,
    os: 'macos',
    arch: 'aarch64',
    role: 'workstation',
    user_name: 'Paul',
    person_role: 'editor',
    enrolled_at: 0,
    last_seen_at: NOW - 60,
    agent_version: '1.0.0',
    os_version: null,
    hostname: null,
    resolve: null,
    revoked_at: null,
    online: true,
    ...change,
  };
}
const nas = (change: Partial<Machine> = {}) =>
  machine(9, { name: 'Le NAS', role: 'depot', ...change });

const counts = (change: Partial<CopyCounts> = {}): CopyCounts => ({
  files: 10,
  originals: 4,
  copies: [0, 0, 10, 0],
  alone: 0,
  alone_originals: 0,
  offloaded: 0,
  unsure: 0,
  damaged: 0,
  missing: 0,
  ...change,
});

const safety = (total: Partial<CopyCounts> = {}, holders: Record<number, number> = {}): Safety => ({
  total: counts(total),
  projects: [],
  files: [],
  next: null,
  machines: Object.entries(holders).map(([id, alone]) => ({
    id: Number(id),
    silent: false,
    storage: null,
    low: false,
    alone,
    offloaded: 0,
  })),
});

const verdict = (answer: Verdict['answer'], ...why: Attention[]): Verdict => ({
  answer,
  why,
  others: [],
});
const said = (...of: Parameters<typeof headline>) => {
  const { title, help, action, rest, answer } = headline(...of);
  return {
    answer,
    title: t(title.key, title.values),
    help: help.map((line) => t(line.key, line.values)).join(' '),
    to: action?.route.page ?? null,
    rest: rest.map((item) => item.kind),
  };
};
const rush = (count: number): Attention => ({ kind: 'rush_alone', severity: 'bad', count });

describe('the answer of the first page', () => {
  it('promises nothing before the copies are counted', () => {
    expect(said(verdict('no'), undefined, []).title).toBe('Banc compte les copies…');
    expect(headline(verdict('no'), undefined, []).answer).toBe('loading');
    expect(headline(verdict('no'), null, []).answer).toBe('loading');
  });

  it('never says that every file exists twice', () => {
    expect(said(verdict('no'), safety(), []).title).toBe("Tout est à l'abri");
    // A sound that the NAS alone has is safe, and is in one place.
    const single = safety({ copies: [0, 3, 7, 0] });
    expect(said(verdict('no'), single, []).title).toBe("Tout est à l'abri");
    const none = safety({ files: 0, copies: [0, 0, 0, 0] });
    expect(said(verdict('no'), none, []).title).toBe("Aucun fichier pour l'instant");
  });

  it('names the machine that holds what could be lost', () => {
    const total = { alone: 12, alone_originals: 12, copies: [0, 12, 5, 0] } as const;
    const found = safety({ ...total, copies: [...total.copies] }, { 1: 12, 9: 0 });
    const answer = said(verdict('yes', rush(12)), found, [machine(1), nas()]);
    expect(answer.title).toBe("12 rushes n'existent qu'à un seul endroit");
    expect(answer.help).toBe(
      "Ils sont sur Poste 1. Laissez-le allumé, avec le NAS\u00a0: Banc les copie tout seul. Tout le reste est à l'abri.",
    );
    expect(answer.to).toBe('files');
  });

  it('names nobody when several machines are concerned, or one of the same name is', () => {
    const found = safety({ alone: 3, alone_originals: 3 }, { 1: 2, 2: 1 });
    const answer = said(verdict('yes', rush(3)), found, [machine(1), machine(2), nas()]);
    expect(answer.title).toBe("3 rushes n'existent qu'à un seul endroit");
    expect(answer.help).toContain('les postes qui les ont');
  });

  it('does not say that a machine that is off copies something', () => {
    const found = safety({ alone: 1, alone_originals: 1 }, { 1: 1 });
    const team = [machine(1, { online: false }), nas()];
    const answer = said(verdict('yes', rush(1)), found, team);
    expect(answer.title).toBe("1 rush n'existe qu'à un seul endroit");
    expect(answer.help).toContain('Il est sur Poste 1, hors ligne. Rallumez-le');
  });

  it('asks for a workstation when only the NAS has a rush, and for a NAS without one', () => {
    const found = safety({ alone: 1, alone_originals: 1 }, { 9: 1 });
    expect(said(verdict('yes', rush(1)), found, [nas()]).help).toContain('sur deux machines');
    const alone = safety({ alone: 1, alone_originals: 1 }, { 1: 1 });
    expect(said(verdict('yes', rush(1)), alone, [machine(1)]).help).toContain('pas de NAS');
  });

  it('does not send anyone to a NAS that does not answer', () => {
    const found = safety({ alone: 2, alone_originals: 2 }, { 9: 2 });
    found.machines[0]!.silent = true;
    const { help } = said(verdict('yes', rush(2)), found, [machine(1), nas()]);
    expect(help).toContain('Ils sont sur Le NAS, qui ne répond plus');
    expect(help).not.toContain('récupérez');
  });

  it('tells the rushes left to the NAS on purpose, without alarm nor promise', () => {
    const found = safety({ offloaded: 12 });
    const team = [machine(1), nas()];
    const answer = said(verdict('no'), found, team);
    expect(answer).toMatchObject({ answer: 'no', title: 'Tout est à sa place', rest: [] });
    // Not true of the rushes of the line below.
    expect(answer.help).toContain('sauf ceux laissés au NAS par choix');
    const line = chosen(found);
    expect(line?.route.page).toBe('files');
    expect(t(line!.text.key, line!.text.values)).toBe(
      '12 rushes sont seulement au NAS, par choix. Si le NAS tombe en panne, ils sont perdus.',
    );
    // Beside an alert too, and never without one of them.
    expect(chosen(safety({ alone: 1, alone_originals: 1, offloaded: 1 }))).not.toBeNull();
    expect(chosen(safety())).toBeNull();
    expect(chosen(null)).toBeNull();
    expect(chosen(undefined)).toBeNull();
  });

  it('puts what is lost before the rest, and keeps the rest', () => {
    const answer = said(
      verdict('yes', { kind: 'backup_late', severity: 'bad' }, rush(2), {
        kind: 'missing',
        severity: 'bad',
        count: 1,
      }),
      safety(),
      [],
    );
    expect(answer.title).toBe('1 fichier est introuvable');
    expect(answer.rest).toEqual(['rush_alone', 'backup_late']);
  });

  it('never says that all is well in doubt', () => {
    const doubt = said(verdict('unknown', { kind: 'safety_unknown', severity: 'warn' }), null, []);
    expect(doubt.title).toBe("On ne sait pas si tout est à l'abri");
    const unsure: Attention = { kind: 'unsure', severity: 'warn', count: 2 };
    expect(said(verdict('unknown', unsure), safety({ unsure: 2 }), []).title).toBe(
      'On ne peut pas tout garantir',
    );
  });

  it('has words for every danger', () => {
    const kinds = ['no_admin_key', 'backup_none', 'backup_never', 'backup_late', 'backup_library'];
    for (const kind of kinds) {
      const item = { kind, severity: 'bad' } as Attention;
      const answer = said(verdict('yes', item), safety(), []);
      expect(answer.title, kind).not.toContain('{');
      expect(answer.help, kind).not.toBe('');
    }
  });
});

describe('what is left to do', () => {
  it('leads to the machine, unless two have its name', () => {
    const item: Attention = { kind: 'space_low', severity: 'warn', machine: 'Poste 1' };
    expect(toDo(item, [machine(1)]).route).toEqual({ page: 'machine', id: 1 });
    const twins = [machine(1), machine(2, { name: 'Poste 1' })];
    expect(toDo(item, twins).route).toEqual({ page: 'team' });
  });

  it('says why an installation failed, and what is created in the application', () => {
    const failed: Attention = {
      kind: 'failed',
      severity: 'bad',
      machine: 'Poste 1',
      package: 'glow',
      error: 'not enough free space',
    };
    const { text, why } = toDo(failed, [machine(1)]);
    expect(t(text.key, text.values)).toBe("Poste 1 n'a pas pu installer glow.");
    expect(why).toEqual({ key: 'failure.space' });
    expect(toDo({ kind: 'no_admin_key', severity: 'bad' }, []).route).toBeNull();
  });
});

describe('a machine', () => {
  const report = (
    change: Partial<MachinePackages['report']>,
    ...states: MachinePackages['report']['packages'][0]['state'][]
  ): MachinePackages => ({
    machine_id: 1,
    reported_at: NOW,
    report: {
      manifest_version: 3,
      refused: null,
      resolve_mismatch: false,
      resolve_required: null,
      packages: states.map((state, index) => ({
        id: `p${index}`,
        version: '1',
        state,
        error: null,
        instructions: null,
      })),
      ...change,
    },
  });
  const keys = (...of: Parameters<typeof troubles>) => troubles(...of).map(({ text }) => text.key);

  it('is off or never came, but not "off since"', () => {
    expect(presenceOf(machine(1), NOW).text.key).toBe('machine.online');
    expect(presenceOf(machine(1, { online: false }), NOW).text.values).toEqual({
      when: 'il y a 1\u00a0min',
    });
    const never = machine(1, { online: false, last_seen_at: null });
    expect(presenceOf(never, NOW).text.key).toBe('machine.never_seen');
  });

  it('says the worst first', () => {
    const line = report({ resolve_mismatch: true, resolve_required: '21.1' }, 'failed', 'manual');
    expect(keys(machine(1), line, undefined, 3)).toEqual([
      'machine.resolve_mismatch',
      'machine.failed',
      'machine.manual',
    ]);
  });

  it('says that its Banc is too old for the new projects', () => {
    const old = machine(1, { numbered_folders: false });
    expect(keys(old, undefined, undefined, null)).toEqual(['machine.old_folders']);
  });

  it('says that someone else in the library has a newer Resolve', () => {
    const older = machine(1, {
      older_resolve: {
        machine_id: 1,
        user: 'Léa',
        machine: 'MAC',
        version: '21.0.4',
        newer_machine: 'PC',
        newer_version: '21.1',
      },
    });
    const [found] = troubles(older, undefined, undefined, null);
    expect(found?.tone).toBe('warn');
    expect(found?.text).toEqual({
      key: 'machine.older_resolve',
      values: { version: '21.0.4', other: 'PC', newer: '21.1' },
    });
    expect(attention([older], [], null, true).map((item) => item.kind)).toEqual(['older_resolve']);
  });

  it('is behind only when nothing worse is said', () => {
    expect(keys(machine(1), report({ manifest_version: null }), undefined, 3)).toEqual([
      'machine.behind',
    ]);
    expect(keys(machine(1), report({ manifest_version: 2 }, 'failed'), undefined, 3)).toEqual([
      'machine.failed',
    ]);
    expect(keys(machine(1), report({}, 'installed'), undefined, 3)).toEqual([]);
    expect(keys(machine(1), undefined, undefined, 3)).toEqual([]);
  });

  it('is worse when the NAS is full', () => {
    const state = { id: 1, silent: false, storage: null, low: true, alone: 0, offloaded: 0 };
    expect(troubles(machine(1), undefined, state, null)[0]?.tone).toBe('warn');
    expect(troubles(nas(), undefined, state, null)[0]?.tone).toBe('bad');
  });
});

describe('the copies of a project', () => {
  const said = (change: Partial<CopyCounts>) => {
    const found = copiesOf(counts(change))!;
    return t(found.text.key, found.text.values);
  };

  it('says the worst of its files', () => {
    expect(said({ missing: 1, damaged: 1, alone: 4 })).toBe('2 fichiers introuvables ou abîmés');
    expect(said({ alone: 1, unsure: 3 })).toBe('1 fichier en un seul endroit');
    expect(said({ unsure: 1 })).toContain('pas sûre');
    expect(said({ files: 0, copies: [0, 0, 0, 0] })).toBe('Aucun fichier');
    expect(said({ alone: 1, offloaded: 3 })).toBe('1 fichier en un seul endroit');
    expect(said({ offloaded: 3 })).toBe('3 rushes seulement au NAS, par choix');
  });

  it('uses the same words for every safe project', () => {
    expect(said({})).toBe("Tout à l'abri");
    expect(said({ copies: [0, 1, 9, 0] })).toBe("Tout à l'abri");
    expect(copiesOf(undefined)).toBeNull();
  });
});

describe('the first visits', () => {
  const steps = (...of: Parameters<typeof firstSteps>) =>
    firstSteps(...of)?.map(({ state }) => state) ?? null;

  it('goes one step at a time', () => {
    expect(steps(false, [], [], undefined)).toEqual(['now', 'later', 'later']);
    expect(steps(true, [], [], undefined)).toEqual(['done', 'now', 'later']);
    expect(steps(true, [machine(1)], [], undefined)).toEqual(['done', 'now', 'done']);
    expect(steps(true, [nas()], [], undefined)).toEqual(['done', 'done', 'now']);
  });

  it('leaves the place to the answer once there is something to lose', () => {
    expect(steps(true, [machine(1), nas()], [], undefined)).toBeNull();
    expect(steps(false, [], [{ id: 1 }], undefined)).toBeNull();
    expect(steps(true, [], [], safety())).toBeNull();
  });

  it('does not count a revoked machine', () => {
    expect(steps(true, [nas({ revoked_at: 1 })], [], undefined)).toEqual(['done', 'now', 'later']);
  });

  it('knows that an invitation is on its way', () => {
    const invite = (role: InviteRow['machine_role'], status: InviteRow['status']) =>
      ({ machine_role: role, status }) as InviteRow;
    expect(isInvited('nas', [invite('depot', 'pending')])).toBe(true);
    expect(isInvited('nas', [invite('depot', 'expired')])).toBe(false);
    expect(isInvited('person', [invite('depot', 'pending')])).toBe(false);
    expect(isInvited('person', [invite('workstation', 'pending')])).toBe(true);
    expect(isInvited('key', [invite('workstation', 'pending')])).toBe(false);
  });
});

describe('the backup line', () => {
  it('only speaks of a backup that the NAS read again', () => {
    expect(backupLine(null, NOW)).toBeNull();
    const status = { last_good: null, failed_at: NOW } as BackupStatus;
    expect(backupLine(status, NOW)).toBeNull();
    const good = { last_good: { made_at: NOW - 60, library: { state: 'off' } } } as BackupStatus;
    expect(backupLine(good, NOW)?.values).toEqual({ when: 'il y a 1\u00a0min' });
  });
});
