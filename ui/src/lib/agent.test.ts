import { describe, expect, it } from 'vitest';

import type { ResolveInstaller } from './api';
import {
  asksForDisk,
  CommandError,
  commands,
  inWindow,
  handOverNotes,
  isOlder,
  libraryMayChange,
  mayRetire,
  libraryOffered,
  needsPerson,
  nextLibraryStep,
  isLow,
  isOld,
  keptGroups,
  openBlock,
  linkWarnings,
  behindText,
  openNotes,
  openProgress,
  notReceived,
  personOf,
  consolidationGroups,
  jobState,
  machineState,
  renderBlock,
  renderGroups,
  originalsBlock,
  originalsLeft,
  proxyEnd,
  resolveNotice,
  proxyFailures,
  proxySkips,
  rushesBlock,
  versionOutcome,
  volumeWarning,
  type ConnectionState,
  type ConsolidationStage,
  type Disk,
  type Enrollment,
  type HandOverReport,
  type RenderJob,
  type TunnelState,
  RESTART_MS,
  silence,
  UPDATE_MS,
} from './agent';
import { hasMessage, t } from './i18n';

describe('commands', () => {
  it('passes the arguments with the names the Rust side expects', async () => {
    const calls: [string, unknown][] = [];
    const client = commands(async <T>(command: string, args?: Record<string, unknown>) => {
      calls.push([command, args]);
      return undefined as T;
    });
    await client.keepInvitation('https://banc.example.com', 'abc-def');
    await client.enrollWithLink('banc://join?test', 'Station 3');
    await client.adminKeyConfirm('7K3QD');
    expect(calls).toEqual([
      ['keep_invitation', { first: 'https://banc.example.com', key: 'abc-def' }],
      ['enroll', { link: 'banc://join?test', name: 'Station 3' }],
      ['admin_key_confirm', { lastGroup: '7K3QD' }],
    ]);
  });

  it('copies a card and asks where it stands', async () => {
    const calls: unknown[] = [];
    const client = commands(<T>(command: string, args?: Record<string, unknown>) => {
      calls.push([command, args]);
      return Promise.resolve([] as T);
    });
    await client.shootCard('Film', '/card', true);
    await client.copyCard('Film', { source: '/card', day: 3, camera: 'A' }, false);
    await client.sendRushes('Film');
    await client.moveCard('Film', 'Rushes/A', 4, 'B');
    await client.checkCards('Film', true);
    expect(calls).toEqual([
      ['ingest_auto', { project: 'Film', source: '/card', rushesLater: true }],
      [
        'ingest_copy',
        { project: 'Film', source: '/card', day: 3, camera: 'A', rushesLater: false },
      ],
      ['ingest_send', { project: 'Film' }],
      ['ingest_move', { project: 'Film', folder: 'Rushes/A', day: 4, camera: 'B' }],
      ['ingest_check', { project: 'Film', seen: true }],
    ]);
  });

  it('synchronizes a project by name', async () => {
    const calls: [string, unknown][] = [];
    const client = commands(async <T>(command: string, args?: Record<string, unknown>) => {
      calls.push([command, args]);
      return undefined as T;
    });
    await client.syncProject('Film');
    await client.keepProject('Film', 'nothing');
    await client.projectStates(['Film']);
    await client.createProject('Film', 3);
    await client.openProject('Film', true);
    await client.projectFiles(7, 'logo', true, null);
    await client.fileHistory(7, 'logo.png', 4);
    await client.retireFile(7, 'logo.png', 4, true);
    await client.restoreFile('Film', 'logo.png', 2, 4);
    await client.timelineReview('Film', { export: null, start: null });
    await client.addReview('Film', 't1', { export: 3, start: 'timeline' });
    await client.removeReview('Film', 't1');
    expect(calls).toEqual([
      ['project_sync', { name: 'Film' }],
      ['project_keep', { name: 'Film', keep: 'nothing' }],
      ['project_states', { names: ['Film'] }],
      ['project_create', { name: 'Film', template: 3 }],
      ['project_open', { name: 'Film', closeProject: true, freed: null }],
      ['project_files', { project: 7, search: 'logo', retired: true, before: null }],
      ['project_history', { project: 7, path: 'logo.png', before: 4 }],
      ['project_retire', { project: 7, path: 'logo.png', revision: 4, retired: true }],
      ['project_restore', { name: 'Film', path: 'logo.png', revision: 2, base: 4 }],
      ['timeline_review', { name: 'Film', export: null, start: null }],
      ['timeline_review_add', { name: 'Film', timeline: 't1', export: 3, start: 'timeline' }],
      ['timeline_review_remove', { name: 'Film', timeline: 't1' }],
    ]);
  });

  it('turns a refusal into a CommandError with its code', async () => {
    const client = commands(async () => {
      throw { code: 'agent_unreachable', message: 'no socket' };
    });
    const error = await client.status().catch((e: unknown) => e);
    expect(error).toBeInstanceOf(CommandError);
    expect((error as CommandError).code).toBe('agent_unreachable');
  });

  it('keeps a failure without a code readable', async () => {
    const client = commands(async () => {
      throw 'boom';
    });
    const error = (await client.status().catch((e: unknown) => e)) as CommandError;
    expect(error.code).toBe('unknown');
    expect(error.message).toBe('boom');
  });
});

describe('inWindow', () => {
  it('detects the Tauri window', () => {
    expect(inWindow({ __TAURI_INTERNALS__: {} })).toBe(true);
    expect(inWindow({})).toBe(false);
  });
});

describe('silence', () => {
  it('offers the installation only when the service is not registered', () => {
    expect(silence(false, undefined, 0)).toBe('missing');
    expect(silence(true, undefined, 0)).toBe('waiting');
    expect(silence(true, 'up_to_date', RESTART_MS)).toBe('stopped');
  });

  it('is patient during an update, not forever', () => {
    expect(silence(true, 'installing', RESTART_MS)).toBe('updating');
    expect(silence(true, 'downloading', RESTART_MS)).toBe('updating');
    expect(silence(true, 'installing', UPDATE_MS)).toBe('stopped');
  });
});

describe('needsPerson', () => {
  it('stays quiet unless the user has something to do', () => {
    for (const state of ['ready', 'volume_missing', 'resolve_missing', 'confirmed'] as const) {
      expect(needsPerson({ state })).toBe(false);
    }
    expect(needsPerson(null)).toBe(false);
    expect(needsPerson({ state: 'resolve_open' })).toBe(true);
    expect(needsPerson({ state: 'never_started' })).toBe(true);
    expect(
      needsPerson({
        state: 'manual',
        reason: 'unsupported',
        root: '/Volumes/Banc',
        mapped: 'B:\\',
      }),
    ).toBe(true);
  });
});

describe('the shared library', () => {
  const at = (state: 'off' | 'joined' | 'resolve_closed' | 'not_declared' | 'not_selected') => ({
    state,
    prepared: false,
  });
  const unverified = (reason: string) => ({
    state: 'unverified' as const,
    reason,
    prepared: false,
  });

  it('does not ask Resolve twice for a library it did not open', () => {
    expect(nextLibraryStep(null)).toBe('when_idle');
    expect(nextLibraryStep(at('not_declared'))).toBe('when_idle');
    expect(nextLibraryStep(at('not_selected'))).toBe('look');
    expect(nextLibraryStep(unverified('timed_out'))).toBe('look');
    expect(nextLibraryStep(unverified('scripting_disabled'))).toBe('when_idle');
  });

  it('never looks again once joined', () => {
    expect(libraryMayChange(at('joined'), 'open')).toBe(false);
    expect(libraryMayChange(at('joined'), 'waiting_for_resolve')).toBe(false);
  });

  it('rests only while the tunnel waits for Resolve', () => {
    for (const state of ['resolve_closed', 'off'] as const) {
      expect(libraryMayChange(at(state), 'waiting_for_resolve')).toBe(false);
      // The tunnel opened during the look, Resolve was closed and opened
      // again without the tunnel noticing, or the agent did not answer.
      expect(libraryMayChange(at(state), 'open')).toBe(true);
      expect(libraryMayChange(at(state), 'port_taken')).toBe(true);
      expect(libraryMayChange(at(state), 'database_unreachable')).toBe(true);
    }
  });

  it('keeps looking while something waits for the person', () => {
    expect(libraryMayChange(at('not_declared'), 'open')).toBe(true);
    expect(libraryMayChange(unverified('python_missing'), 'open')).toBe(true);
    expect(libraryMayChange(null, 'waiting_for_resolve')).toBe(true);
  });

  it('forgets everything when the library went away during a look', () => {
    for (const tunnel of ['off', 'unknown'] as const) {
      expect(libraryOffered(tunnel)).toBe(false);
      expect(libraryMayChange(null, tunnel)).toBe(false);
      expect(libraryMayChange(at('not_declared'), tunnel)).toBe(false);
    }
    expect(libraryOffered('waiting_for_resolve')).toBe(true);
  });
});

describe('versions', () => {
  it('compares number by number', () => {
    expect(isOlder('0.1.0', '0.4.0')).toBe(true);
    expect(isOlder('0.9.0', '0.10.0')).toBe(true);
    expect(isOlder('0.4.0', '0.4.0')).toBe(false);
    expect(isOlder('1.0.0', '0.9.9')).toBe(false);
  });
});

describe('the disk of the volume', () => {
  const disk = (id: string): Disk => ({ id, name: id, free: 1, total: 2, internal: true });

  it('is asked once, and only when there is a choice', () => {
    const two = [disk('a'), disk('b')];
    expect(asksForDisk({ volume: 'absent', disks: two, preferred: 'a' })).toBe(true);
    expect(asksForDisk({ volume: 'absent', disks: [disk('a')], preferred: 'a' })).toBe(false);
    for (const volume of ['ready', 'missing', 'unknown'] as const) {
      expect(asksForDisk({ volume, disks: two, preferred: 'a' })).toBe(false);
    }
  });

  it('is named when it is not connected', () => {
    expect(volumeWarning({ state: 'missing', disk: 'Rushes' })).toEqual({
      key: 'volume.missing_disk',
      values: { disk: 'Rushes' },
    });
    expect(volumeWarning({ state: 'missing' })?.key).toBe('volume.missing');
    expect(volumeWarning({ state: 'absent' })).toBeNull();
    expect(volumeWarning(undefined)).toBeNull();
  });
});

describe('opening in Resolve', () => {
  const blocked = (reason: string, ...detail: string[]) =>
    openBlock({ state: 'blocked', reason, detail });

  it('says what blocks', () => {
    expect(blocked('packages', 'lut', 'plugin')).toEqual({
      key: 'open.blocked.packages',
      values: { detail: 'lut, plugin' },
    });
    expect(blocked('error', 'volume_missing').key).toBe('error.volume_missing');
    expect(blocked('library', 'port_taken').key).toBe('library.blocked.port_taken');
    for (const unknown of [blocked('new_reason'), blocked('error', 'x'), blocked('error')]) {
      expect(unknown.key).toBe('error.unknown');
    }
  });

  it('says why the files of a timeline are not known', () => {
    const why = (reason: string, ...detail: string[]) =>
      originalsBlock({ state: 'blocked', reason, detail }).key;
    expect(why('other_project')).toBe('originals.blocked.other_project');
    expect(why('no_timeline')).toBe('originals.blocked.no_timeline');
    expect(why('never_opened')).toBe('versions.blocked.never_opened');
    expect(why('not_synchronized')).toBe('versions.blocked.not_synchronized');
    expect(why('library_not_selected')).toBe('open.blocked.library_not_selected');
    expect(why('error', 'volume_missing')).toBe('error.volume_missing');
  });

  it('groups the files imported from elsewhere', () => {
    const file = (name: string, stage: ConsolidationStage) => ({
      source: `/Users/lea/${name}`,
      name,
      clips: 1,
      ...stage,
    });
    const answer = {
      state: 'listed' as const,
      replace: true,
      stopped: null,
      files: [
        file('a.wav', { stage: 'done', target: 'Audio/a.wav', at: 1 }),
        file('b.wav', { stage: 'waiting', reason: null }),
        file('c.wav', { stage: 'waiting', reason: 'refused' }),
        file('d.wav', { stage: 'waiting', reason: 'reason of a newer version' }),
        file('e.r3d', { stage: 'skipped', reason: 'camera' }),
        file('f.mov', { stage: 'ask', bytes: 5 }),
      ],
      no_file: { count: 0, names: [] },
      absent: { count: 30, names: ['g.mov'] },
      error: null,
    };
    expect(consolidationGroups(answer)).toEqual([
      { key: 'consolidation.done', n: 1, names: ['Audio/a.wav'] },
      { key: 'consolidation.waiting', n: 2, names: ['b.wav', 'd.wav'] },
      { key: 'consolidation.waiting.refused', n: 1, names: ['c.wav'] },
      { key: 'consolidation.skipped.camera', n: 1, names: ['e.r3d'] },
      { key: 'consolidation.absent', n: 30, names: ['g.mov'] },
    ]);
  });

  it('says how the proxies ended', () => {
    const run = {
      started_at: 1,
      total: 3,
      done: 2,
      linked: 1,
      current: null,
      percent: 0,
      failed: [
        { name: 'A001', reason: 'different' },
        { name: 'A002', reason: 'reason of a newer version' },
      ],
      end: null,
    };
    const values = { done: 2, total: 3 };
    expect(proxyEnd(run)).toEqual({ key: 'rushes.end.cut', values });
    for (const how of ['stopped', 'stopped_in_resolve'] as const) {
      expect(proxyEnd({ ...run, end: { how } })).toEqual({ key: `rushes.end.${how}`, values });
      expect(hasMessage(`rushes.end.${how}`)).toBe(true);
    }
    const end = { how: 'done' as const };
    expect(proxyEnd({ ...run, end }).key).toBe('rushes.end.partly');
    const whole = { key: 'rushes.end.done', values: { n: 3 } };
    expect(proxyEnd({ ...run, failed: [], end })).toEqual(whole);
    const blocked = { how: 'blocked' as const, reason: 'resolve_rendering' };
    expect(proxyEnd({ ...run, end: blocked }).key).toBe('rushes.blocked.resolve_rendering');
    expect(proxyFailures(run)).toEqual([
      { key: 'rushes.failed.different', n: 1, names: ['A001'] },
      { key: 'rushes.failed', n: 1, names: ['A002'] },
    ]);
  });

  it('says why the rushes wait', () => {
    const key = (reason: string, detail: string[] = []) => rushesBlock(reason, detail).key;
    expect(key('other_project')).toBe('rushes.blocked.other_project');
    expect(key('never_opened')).toBe('versions.blocked.never_opened');
    expect(key('resolve_busy')).toBe('open.blocked.resolve_busy');
    expect(key('resolve_dialog')).toBe('open.blocked.resolve_dialog');
    // The end of a run has no detail.
    expect(key('volume_missing')).toBe('error.volume_missing');
    expect(key('error', ['project_disk'])).toBe('error.project_disk');
    expect(key('brand_new')).toBe('error.unknown');
    const plan = {
      state: 'plan' as const,
      render: 0,
      link: 0,
      seconds: 0,
      bytes: 0,
      available: 0,
      fits: true,
      skipped: [
        { reason: 'lut', count: 30, names: ['A001'] },
        { reason: 'brand_new', count: 1, names: ['A002'] },
      ],
    };
    expect(proxySkips(plan)).toEqual([
      { key: 'rushes.skipped.lut', n: 30, names: ['A001'] },
      { key: 'rushes.skipped', n: 1, names: ['A002'] },
    ]);
  });

  it('groups the renders that the team does not have', () => {
    const render = (name: string) => ({ name, folder: '/Users/lea/Desktop', timeline: 'Film' });
    const several = { ...render('a.mov'), stage: 'skipped' as const, reason: 'several' };
    const newer = { ...render('b.mov'), stage: 'skipped' as const, reason: 'of a newer version' };
    const first = { ...render('c.mov'), stage: 'waiting' as const, reason: null };
    const old = { ...render('d.mov'), stage: 'old' as const };
    const older = { ...render('e.mov'), stage: 'old' as const };
    expect(renderGroups([several, newer, first, old, older])).toEqual([
      { key: 'renders.skipped.several', renders: [several] },
      { key: 'renders.skipped', renders: [newer] },
      { key: 'renders.waiting', renders: [first] },
      { key: 'renders.old', renders: [old, older] },
    ]);
  });

  it('says where a render of the queue stands', () => {
    const job: RenderJob = {
      id: 1,
      order: { project: 7, version: 3, timeline: 'Film', preset: 'ProRes', not_before: 500 },
      asked_by: 2,
      user: 'Léa',
      machine: 'mac-lea',
      asked_at: 100,
      state: 'waiting',
      renderer: null,
      failure: null,
      ended_at: null,
    };
    expect(jobState(job, 499).key).toBe('queue.state.later');
    expect(jobState(job, 500).key).toBe('queue.state.waiting');
    const renderer = { id: 4, name: 'rendu-1' };
    expect(jobState({ ...job, state: 'running', renderer }, 600)).toEqual({
      key: 'queue.state.running',
      values: { machine: 'rendu-1' },
    });
    const failed = (failure: string, missing?: string[]) =>
      jobState({ ...job, state: 'failed', failure, missing }, 600);
    expect(failed('originals_missing', ['A001.mov', 'voix.wav'])).toEqual({
      key: 'queue.failed.originals_missing',
      values: { names: 'A001.mov, voix.wav' },
    });
    expect(failed('originals_missing').key).toBe('queue.failed.originals_missing.unnamed');
    expect(failed('disk_full').key).toBe('queue.failed.disk_full');
    expect(failed('invented_later').key).toBe('queue.failed');
  });

  it('says what stops each machine', () => {
    const machine = (obstacle: string | null) => ({ id: 1, name: 'a', user: 'b', obstacle });
    expect(machineState(machine(null), 1)).toBe('queue.machine.chosen');
    expect(machineState(machine(null), 2)).toBe('queue.machine.free');
    for (const obstacle of [
      'offline',
      'no_resolve',
      'resolve_version',
      'manifest_behind',
      'packages',
      'silent',
      'not_allowed',
      'rendering',
      'in_use',
      'switchover',
    ]) {
      expect(machineState(machine(obstacle), 2)).toBe(`queue.machine.${obstacle}`);
    }
    expect(machineState(machine('invented_later'), 2)).toBe('queue.machine.unknown');
  });

  it('has words for every render that is not asked', () => {
    const key = (reason: string, detail: string[] = []) =>
      renderBlock({ state: 'blocked', reason, detail }).key;
    for (const reason of [
      'other_project',
      'preset_missing',
      'timeline_missing',
      'originals_missing',
      'originals_not_sent',
      'render_queue_full',
    ]) {
      expect(key(reason)).toBe(`queue.blocked.${reason}`);
    }
    expect(key('resolve_needed')).toBe('versions.blocked.resolve_needed');
    expect(key('library_not_selected')).toBe('open.blocked.library_not_selected');
    expect(key('error', ['server_unreachable'])).toBe('error.server_unreachable');
  });

  it('names what is left out of the originals', () => {
    const plan = {
      files: ['Rushes/a.mov'],
      bytes: 5,
      here: 0,
      unpublished: [],
      retired: ['Graphics/logo.png'],
      outside: ['/Users/lea/a.mov'],
      available: 10,
      fits: true,
    };
    const found = { state: 'found' as const, timeline: 'Film', generated: 2, unopened: [], plan };
    expect(originalsLeft(found)).toEqual([
      { key: 'originals.retired', values: { n: 1 }, names: ['Graphics/logo.png'] },
      { key: 'originals.outside', values: { n: 1 }, names: ['/Users/lea/a.mov'] },
      { key: 'originals.generated', values: { n: 2 }, names: [] },
    ]);
    const issue = (path: string) => ({ path, kind: 'failed' as const, detail: '' });
    const report = {
      folder: '',
      published: 0,
      received: 0,
      on_demand: 0,
      on_demand_bytes: 0,
      conflicts: [],
      issues: [issue('Rushes/a.mov'), issue('Audio/b.wav')],
    };
    expect(notReceived(plan.files, report)).toEqual(['Rushes/a.mov']);
  });

  it('says how a version ended', () => {
    expect(versionOutcome({ state: 'published', number: 4 })).toEqual({
      key: 'versions.published',
      values: { number: 4 },
    });
    expect(versionOutcome({ state: 'restored', name: 'Film (version 4)' }).values).toEqual({
      name: 'Film (version 4)',
    });
    const why = (reason: string) => versionOutcome({ state: 'blocked', reason, detail: [] }).key;
    expect(why('not_exported')).toBe('versions.blocked.not_exported');
    // In the words of the opening when they are the same.
    expect(why('library_not_selected')).toBe('open.blocked.library_not_selected');
    expect(why('new_reason')).toBe('error.unknown');
  });

  it('follows the opening', () => {
    expect(openProgress(null).key).toBe('open.progress.synchronizing');
    expect(openProgress({ state: 'synchronizing', done: 0, total: 0 }).key).toBe(
      'open.progress.synchronizing',
    );
    expect(openProgress({ state: 'synchronizing', done: 1, total: 2 })).toEqual({
      key: 'open.progress.files',
      values: { done: 1, total: 2 },
    });
    expect(openProgress({ state: 'waiting', by: 'Léa' }).values).toEqual({ by: 'Léa' });
    expect(openProgress({ state: 'starting_resolve' }).key).toBe('open.progress.starting_resolve');
  });

  it('only tells what is worth telling', () => {
    const opened = {
      state: 'opened' as const,
      name: 'Film',
      created: false,
      refused: [],
      unchecked: false,
      duplicate: null,
    };
    expect(openNotes(opened, { name: 'Film' })).toEqual([]);
    const notes = openNotes(
      { ...opened, name: 'Film v2', created: true, unchecked: true, duplicate: 'Film (3f2a9c1b)' },
      { name: 'Film', layout: 'numbered' },
    );
    expect(notes[3]?.values).toEqual({ folder: '04_VIDEOS' });
    expect(notes.map((note) => note.key)).toEqual([
      'open.duplicate',
      'open.other_name',
      'open.unchecked',
      'open.by_hand',
      'open.collaboration',
    ]);
    const again = openNotes({ ...opened, restored: 4 }, { name: 'Film' });
    expect(again).toEqual([{ key: 'open.restored', values: { number: 4 } }]);
    const kept = (...folders: ('cache' | 'stills')[]) =>
      openNotes({ ...opened, kept: folders }, { name: 'Film' }).map((note) => note.key);
    expect(kept('stills')).toEqual(['open.kept_stills']);
    expect(kept('cache', 'stills')).toEqual(['open.kept_cache']);
  });

  it('names the workstations that do not see a project', () => {
    expect(behindText([], 'new')).toBeNull();
    const one = behindText([{ user: 'Camille', machine: 'MAC' }], 'new')!;
    expect(t(one.key, one.values)).toContain('MAC (Camille) a une version');
    const two = [
      { user: 'Camille', machine: 'MAC' },
      { user: '', machine: 'PC' },
    ];
    const both = behindText(two, 'this')!;
    expect(t(both.key, both.values)).toMatch(/^MAC \(Camille\), PC ont .* ces postes\.$/);
  });
});

describe('several people in a project', () => {
  it('warns about a slow or cut link', () => {
    const warnings = (
      tunnel: TunnelState,
      latency_ms: number | null,
      connection: ConnectionState = 'connected',
    ) =>
      linkWarnings({
        version: '0',
        enrollment: { connection } as Enrollment,
        inventory: { hostname: '', os_version: '', resolve: null },
        tunnel,
        latency_ms,
      }).map((one) => one.key);
    expect(warnings('open', 40)).toEqual([]);
    expect(warnings('open', null)).toEqual([]);
    expect(warnings('open', 41)).toEqual(['team.latency']);
    expect(warnings('waiting_for_resolve', 90)).toEqual(['team.latency']);
    expect(warnings('off', 90)).toEqual([]);
    expect(warnings('database_unreachable', 90)).toEqual(['team.library_lost']);
    expect(warnings('open', null, 'connecting')).toEqual(['team.library_lost']);
    expect(warnings('waiting_for_resolve', null, 'connecting')).toEqual([]);
  });
});

describe('freeing space', () => {
  it('says why files stay and which machine to switch on', () => {
    const kept = (path: string, reason: string, machine: string | null = null) => ({
      path,
      size: 1,
      reason,
      machine,
    });
    const groups = keptGroups([
      kept('a', 'depot_silent', 'Station de Léa'),
      kept('b', 'depot_silent', 'Rendu'),
      kept('c', 'depot_silent', 'Station de Léa'),
      kept('d', 'invented_later'),
    ]);
    expect(groups.map((one) => [one.key, one.values?.n, one.values?.machine])).toEqual([
      ['free.kept.depot_silent', 2, 'Station de Léa'],
      ['free.kept.depot_silent', 1, 'Rendu'],
      ['free.kept.unknown', 1, ''],
    ]);
  });

  it('has words for every reason of the agent', () => {
    for (const reason of [
      'not_published',
      'changed',
      'busy',
      'retired',
      'link',
      'no_depot',
      'depot_silent',
      'contested',
      'unknown',
      'in_use',
      'copying',
      'card',
      'empty',
      'failed',
    ]) {
      expect(hasMessage(`free.kept.${reason}`), reason).toBe(true);
    }
  });

  it('warns under a tenth of the disk and offers after thirty days', () => {
    const space = (available: number, opened: Record<string, number> = {}) => ({
      available,
      total: 100,
      opened,
    });
    expect([isLow(null), isLow(space(10)), isLow(space(9))]).toEqual([false, false, true]);
    const day = 24 * 3600;
    const now = 100 * day;
    expect(isOld(space(9, { Film: now - 30 * day }), 'Film', now)).toBe(true);
    expect(isOld(space(9, { Film: now - 29 * day }), 'Film', now)).toBe(false);
    expect(isOld(space(9), 'Film', now)).toBe(false);
  });
});

describe('the version of Resolve', () => {
  const notice = (
    version: string | null,
    resolve_installer?: ResolveInstaller,
    resolve_mismatch = true,
  ) =>
    resolveNotice({
      version: '0',
      enrollment: null,
      inventory: {
        hostname: '',
        os_version: '',
        resolve: version === null ? null : { edition: null, version },
      },
      packages: {
        manifest_version: 1,
        refused: null,
        resolve_mismatch,
        resolve_required: '21.1',
        resolve_installer,
        packages: [],
      },
    });
  const keys = (found: ReturnType<typeof notice>) => found?.lines.map((line) => line.key);

  it('says nothing when it fits', () => {
    expect(notice('21.1.2', undefined, false)).toBeNull();
  });

  it('says why projects are closed and what to do', () => {
    expect(keys(notice('20.3'))).toEqual([
      'resolve_installer.wrong',
      'resolve_installer.phase.no_installer',
    ]);
    const ready = notice(null, { phase: 'ready' });
    expect(keys(ready)).toEqual(['resolve_installer.absent', 'resolve_installer.phase.ready']);
    expect(ready?.action).toBe('resolve_installer.install');
    expect(notice('20.3', { phase: 'downloading', percent: 42 })?.percent).toBe(42);
    expect(notice('20.3', { phase: 'installing' })?.action).toBeNull();
    expect(keys(notice('20.3', { phase: 'unknown' }))).toEqual(['resolve_installer.wrong']);
  });

  it('offers the installer by hand only when it is there', () => {
    const download = notice('20.3', { phase: 'failed', fault: 'space' });
    expect([download?.action, download?.byHand]).toEqual(['resolve_installer.retry', false]);
    const failed = notice('20.3', {
      phase: 'failed',
      fault: 'installer',
      number: 5,
      by_hand: true,
    });
    expect(failed?.byHand).toBe(true);
    expect(failed?.lines[1]?.values?.number).toBe(5);
    expect(keys(notice('20.3', { phase: 'failed', fault: 'later' }))).toContain(
      'resolve_installer.fault.other',
    );
  });

  it('asks for a restart, and for Resolve when there is none', () => {
    const restart = notice('21.1', { phase: 'restart_needed' }, false);
    expect(keys(restart)).toEqual(['resolve_installer.phase.restart_needed']);
    expect(keys(notice(null, undefined, false))).toEqual(['resolve_installer.absent_free']);
  });
});

describe('handOverNotes', () => {
  const none = { files: 0, bytes: 0 };
  const some = { files: 2, bytes: 2048 };
  const notes = (
    state: HandOverReport['state'],
    left: Partial<HandOverReport['left']> = {},
    unpublished: string[] = [],
  ) =>
    handOverNotes({
      state,
      left: { cache: true, depot: false, for_depot: none, waiting: none, cached: none, ...left },
      sent: none,
      unpublished,
    });
  const keys = (list: ReturnType<typeof notes>) => list.map(({ key }) => key);

  it('says first whether the computer can be turned off', () => {
    expect(keys(notes('ready'))).toEqual(['leave.ready']);
    for (const state of ['cache_off', 'cache_full', 'cache_busy', 'rendering'] as const) {
      expect(keys(notes(state, { waiting: some }))).toEqual([
        'leave.not_ready',
        'leave.waiting',
        `leave.reason.${state}`,
      ]);
    }
    expect(notes('cache_off', { waiting: some })[1]?.values).toEqual({
      files: 2,
      size: '2 Ko',
    });
  });

  it('names the projects that were not published', () => {
    const list = notes('unpublished', {}, ['Film', 'Clip']);
    expect(list[1]).toEqual({
      key: 'leave.reason.unpublished',
      values: { projects: 'Film, Clip' },
    });
  });

  it('always says that the originals wait for the depot', () => {
    expect(keys(notes('ready', { cached: some, for_depot: some }))).toEqual([
      'leave.ready',
      'leave.cached',
      'leave.for_absent_depot',
    ]);
    expect(keys(notes('ready', { depot: true, for_depot: some }))).toContain('leave.for_depot');
  });
});

describe('who works here', () => {
  const enrollment = {
    server: 'https://banc.example.com',
    machine_id: 3,
    name: 'Station 3',
    machine_role: 'workstation',
    admin_fingerprint: 'abc',
    connection: 'connected',
  } as const;

  it('reads a role that older versions take for another', () => {
    const of = (person_role: 'admin' | 'editor' | 'colorist', person_role_exact?: string) =>
      personOf({ ...enrollment, person_role, person_role_exact });
    expect(of('admin')).toBe('admin');
    expect(of('editor', 'camera')).toBe('camera');
    // From a later Banc.
    expect(of('editor', 'pilot')).toBe('editor');
  });

  it('leaves the files of the team to editors and admins', () => {
    expect((['admin', 'editor', 'colorist', 'camera'] as const).filter(mayRetire)).toEqual([
      'admin',
      'editor',
    ]);
  });
});
