import { describe, expect, it } from 'vitest';

import type { Apart, SyncState } from './agent';
import type { Project } from './api';
import { t } from './i18n';
import {
  chosenProject,
  folders,
  isAllAtNas,
  MAX_BLOCKS,
  others,
  standing,
  syncOffer,
  tracks,
  whoIsIn,
  type Media,
  type MediaGroup,
} from './project';

const GB = 1024 ** 3;
const NOW = 1_800_000_000;

const amount = (bytes: number) => ({ files: bytes > 0 ? 1 : 0, bytes });
const group = (name: MediaGroup['class'], folder: string, here: number, away = 0): MediaGroup => ({
  class: name,
  folder,
  here: amount(here),
  away: amount(away),
});
const media = (groups: MediaGroup[], send = 0, receive = 0): Media => ({
  groups,
  to_send: { files: send, bytes: send },
  to_receive: { files: receive, bytes: receive * GB },
});
const synced = (more: Partial<SyncState> = {}): SyncState => ({
  at: NOW - 120,
  report: null,
  failed: null,
  conflicts: [],
  ...more,
});

describe('tracks', () => {
  it('says the same in blocks and in words', () => {
    const all = tracks(
      media([
        group('original', 'Rushes/D01/CamA', 212 * GB),
        group('original', 'Rushes/D02/CamA', 0, 840 * GB),
        group('proxy', 'Rushes/D01/CamA', 38 * GB),
        group('media', 'Audio/Voix', 0, 6 * GB),
        group('media', 'Graphismes', GB),
        group('export', 'Exports', GB),
      ]),
      true,
    );
    expect(all.map((one) => [one.name, t(one.text.key, one.text.values)])).toEqual([
      ['proxy', 'Tous sur ce poste, 38 Go'],
      ['original', '212 Go sur ce poste, 840 Go au NAS'],
      ['sound', 'Tous au NAS, 6 Go'],
      ['image', 'Tous sur ce poste, 1 Go'],
    ]);
    expect(all[1]!.blocks).toEqual([
      { bytes: 212 * GB, here: true, folder: 'Rushes/D01/CamA' },
      { bytes: 840 * GB, here: false, folder: 'Rushes/D02/CamA' },
    ]);
  });

  it('names the NAS only when it has everything', () => {
    const [track] = tracks(media([group('original', 'Rushes/D01', GB, GB)]), false);
    expect(track!.text.key).toBe('media.part_away');
    const [away] = tracks(media([group('original', 'Rushes/D01', 0, GB)]), false);
    expect(away!.text.key).toBe('media.away');
  });

  it('gathers many folders without mixing what is here and what is not', () => {
    const groups = Array.from({ length: 200 }, (_, at) =>
      at % 3 === 0
        ? group('original', `Rushes/D${at}`, at + 1)
        : group('original', `Rushes/D${at}`, 0, at + 1),
    );
    const [track] = tracks(media(groups), true);
    expect(track!.blocks.length).toBeLessThanOrEqual(MAX_BLOCKS);
    for (const here of [true, false]) {
      const drawn = track!.blocks.filter((one) => one.here === here);
      const total = drawn.reduce((sum, one) => sum + one.bytes, 0);
      expect(total).toBe(here ? track!.here.bytes : track!.away.bytes);
    }
  });

  it('draws one folder on both sides, and leaves empty tracks out', () => {
    const all = tracks(media([group('proxy', 'Rushes/D01', 3, 2)]), true);
    expect(all).toHaveLength(1);
    expect(all[0]!.blocks.map((one) => one.here)).toEqual([true, false]);
    expect(tracks(media([]), true)).toEqual([]);
  });
});

describe('the folders and the NAS', () => {
  it('adds up the first folder of each path', () => {
    const rows = folders(
      media([
        group('original', 'Rushes/D01', 5, 3),
        group('proxy', 'Rushes/D01', 1),
        group('media', '', 2),
      ]),
    );
    expect(rows).toEqual([
      { name: 'Rushes', files: 3, bytes: 9, here: 6 },
      { name: '', files: 1, bytes: 2, here: 2 },
    ]);
  });

  it('does not say that an empty project is at the NAS', () => {
    expect(isAllAtNas({ files: 0, at_depot: 0 })).toBe(false);
    expect(isAllAtNas({ files: 2, at_depot: 1 })).toBe(false);
    expect(isAllAtNas({ files: 2, at_depot: 2 })).toBe(true);
  });
});

describe('who is in a project', () => {
  const at = (project: number, machine_id: number, user: string) => ({
    project,
    machine_id,
    user,
    machine: 'Mac',
  });
  const present = [at(7, 1, 'Paul'), at(7, 2, 'Léa'), at(7, 3, 'Anne'), at(8, 4, 'Zoé')];

  it('names the others, then this workstation', () => {
    expect(whoIsIn(present, 7, 1)).toEqual([
      { key: 'team.present', values: { people: 'Léa et Anne', n: 2 } },
      { key: 'team.present_here' },
    ]);
    expect(whoIsIn(present, 8, 1).map((one) => one.key)).toEqual(['team.present']);
    expect(whoIsIn(present, 9, 1)).toEqual([]);
  });

  it('says what keeps two workstations from having it open together', () => {
    const keys = (mine: Apart | undefined, theirs: Apart | undefined) =>
      whoIsIn(
        [
          { ...at(7, 1, 'Paul'), apart: mine },
          { ...at(7, 2, 'Léa'), apart: theirs },
        ],
        7,
        1,
      )
        .map((one) => one.key)
        .slice(0, -1);
    expect(keys(undefined, undefined)).toEqual(['team.present']);
    expect(keys(undefined, 'agent')).toEqual(['team.present_apart', 'team.apart.agent']);
    expect(keys('port', undefined)).toEqual(['team.present_apart', 'team.apart.port_here']);
    expect(keys(undefined, 'port')).toEqual(['team.present_apart', 'team.apart.port']);
    expect(keys('agent', 'server')).toEqual(['team.present_apart', 'team.apart.server']);
    expect(keys(undefined, 'unknown')).toEqual(['team.present_apart', 'team.apart.unknown']);
  });

  it('says nothing of it to someone alone in the project', () => {
    expect(whoIsIn([{ ...at(7, 1, 'Paul'), apart: 'server' }], 7, 1)).toEqual([
      { key: 'team.present_here' },
    ]);
  });

  it('counts someone on two machines once', () => {
    expect(others([...present, at(8, 5, 'Zoé')], 8, 1)).toHaveLength(1);
  });
});

describe('where a project stands', () => {
  it('is up to date only when nothing waits', () => {
    const key = (state: SyncState | undefined, found: Media | null) =>
      standing(state, found, NOW)?.key;
    expect(key(synced(), media([]))).toBe('projects.up_to_date');
    expect(key(synced(), media([], 1))).toBe('projects.last_look');
    expect(key(synced(), media([], 0, 1))).toBe('projects.last_look');
    expect(key(synced({ failed: { at: NOW, code: 'x' } }), media([]))).toBe('projects.last_look');
    expect(key(synced({ at: NOW - 3600 }), media([]))).toBe('projects.last_look');
    expect(key(synced({ keep: 'nothing' }), media([]))).toBe('projects.offloaded');
    // Not looked at yet: nothing more is claimed.
    expect(key(synced(), null)).toBe('projects.last_look');
    expect(key(undefined, media([], 0, 3))).toBe('projects.not_here');
    expect(key(undefined, media([]))).toBe('projects.not_here_empty');
    expect(key(undefined, null)).toBeUndefined();
  });
});

describe('the offer to synchronize', () => {
  const offer = (state: SyncState | undefined, found: Media | null, open: boolean) =>
    syncOffer(state, found, open, NOW);

  it('stays away while Resolve is open and all goes well', () => {
    expect(offer(synced(), media([], 3, 3), true)).toBeNull();
    expect(offer(synced(), media([]), false)).toBeNull();
    expect(offer(synced(), null, false)).toBeNull();
  });

  it('comes when it is the only way', () => {
    expect(offer(undefined, null, false)?.action).toBe('projects.sync_first');
    expect(offer(synced(), media([], 2), false)?.why?.key).toBe('projects.offer.send');
    // What the others sent is on its way.
    expect(offer(synced(), media([], 0, 2), false)).toBeNull();
    const old = synced({ at: NOW - 3600 });
    expect(offer(old, media([], 0, 2), false)?.why?.key).toBe('projects.offer.receive');
    expect(offer(old, media([], 1, 2), false)?.why?.key).toBe('projects.offer.both');
    // The session helper has not come for a long time.
    const quiet = offer(synced({ at: NOW - 3600 }), media([]), true);
    expect(quiet?.why?.key).toBe('projects.offer.asleep');
  });

  it('comes after a failure', () => {
    const failed = synced({ failed: { at: NOW, code: 'agent_unreachable' } });
    expect(offer(failed, null, true)?.action).toBe('projects.sync_retry');
    const report = {
      folder: '',
      published: 0,
      received: 0,
      on_demand: 0,
      on_demand_bytes: 0,
      conflicts: [],
      issues: [{ path: 'a', kind: 'failed' as const, detail: '' }],
    };
    expect(offer(synced({ report }), null, true)?.action).toBe('projects.sync_retry');
    // The NAS was off when files had to go.
    const offload = {
      files: 0,
      bytes: 0,
      alone: 0,
      kept: [],
      kept_files: 1,
      kept_bytes: 1,
      waiting: true,
    };
    const waits = synced({ keep: 'nothing', report: { ...report, issues: [], offload } });
    expect(offer(waits, media([]), false)?.action).toBe('projects.sync_retry');
    // What a synchronization always leaves here is not a reason for another.
    const left = { ...report, issues: [{ path: 'a', kind: 'unfinished' as const, detail: '' }] };
    expect(offer(synced({ report: left }), media([], 1), false)).toBeNull();
  });
});

describe('the project shown', () => {
  it('is the last one chosen, if it can still be opened', () => {
    const project = (id: number, archived_at: number | null = null) =>
      ({ id, archived_at }) as Project;
    const all = [project(1), project(2), project(3, 5)];
    expect(chosenProject(all, 2)?.id).toBe(2);
    expect(chosenProject(all, 3)?.id).toBe(1);
    expect(chosenProject(all, null)?.id).toBe(1);
    expect(chosenProject([project(3, 5)], 3)).toBeNull();
  });
});
