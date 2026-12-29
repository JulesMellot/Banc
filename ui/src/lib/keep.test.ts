import { describe, expect, it } from 'vitest';

import type { FileClass, SyncReport, SyncState } from './agent';
import { change, followed, kept, KEEPS, sizeWith, wants } from './keep';
import type { Media } from './project';

const GB = 1024 ** 3;

const group = (name: FileClass, here: number, away: number) => ({
  class: name,
  folder: '',
  here: { files: here > 0 ? 1 : 0, bytes: here * GB },
  away: { files: away > 0 ? 1 : 0, bytes: away * GB },
});
const media: Media = {
  groups: [
    group('original', 200, 800),
    group('proxy', 30, 10),
    group('media', 5, 0),
    group('export', 1, 2),
  ],
  to_send: { files: 0, bytes: 0 },
  to_receive: { files: 0, bytes: 0 },
};
const disk = (available: number, total = 1000) => ({
  available: available * GB,
  total: total * GB,
  opened: {},
});

describe('what a workstation keeps', () => {
  it('sorts the classes as the agent does', () => {
    const classes: FileClass[] = ['original', 'proxy', 'media', 'export'];
    const wanted = KEEPS.map((keep) => classes.filter((one) => wants(keep, one)));
    expect(wanted).toEqual([classes, ['proxy', 'media'], []]);
  });

  it('is the proxies until someone chooses, and nothing is said of a project not here', () => {
    const state = { at: 1, report: null, failed: null, conflicts: [] } as SyncState;
    expect(kept(state)).toBe('proxies');
    expect(kept({ ...state, keep: 'nothing' })).toBe('nothing');
    expect(kept(undefined)).toBeNull();
  });

  it('says the size before', () => {
    expect(KEEPS.map((keep) => sizeWith(media, keep) / GB)).toEqual([1048, 45, 0]);
  });

  it('says what a choice deletes and brings', () => {
    const of = (to: (typeof KEEPS)[number], space = disk(900)) => {
      const { frees, fetches, fits } = change(media, to, space);
      return [frees.bytes / GB, fetches.bytes / GB, fits];
    };
    expect(of('everything')).toEqual([0, 812, true]);
    expect(of('proxies')).toEqual([201, 10, true]);
    expect(of('nothing')).toEqual([236, 0, null]);
    // 50 GB always stay free, less on a small disk.
    expect(of('everything', disk(862))).toEqual([0, 812, true]);
    expect(of('everything', disk(861))).toEqual([0, 812, false]);
    expect(of('proxies', disk(20, 100))[2]).toBe(true);
    expect(change(media, 'everything', null).fits).toBeNull();
  });

  it('tells how the last synchronization followed the choice', () => {
    const report = { published: 0, received: 0 } as SyncReport;
    expect(followed(null)).toBeNull();
    // An older agent says nothing of it.
    expect(followed(report)).toBeNull();
    const offload = {
      files: 3,
      bytes: 9,
      alone: 2,
      kept: [{ path: 'a', size: 4, reason: 'no_depot', machine: null }],
      kept_files: 1,
      kept_bytes: 4,
      waiting: true,
    };
    expect(followed({ ...report, offload })).toMatchObject({
      freed: { files: 3, bytes: 9 },
      alone: 2,
      stays: { files: 1, bytes: 4 },
      waiting: true,
      leftOut: { files: 0, bytes: 0 },
    });
    expect(followed({ ...report, left_out: 2, left_out_bytes: 5 })?.leftOut.files).toBe(2);
    expect(followed({ ...report, offload: { ...offload, files: 0, kept_files: 0 } })).toBeNull();
  });
});
