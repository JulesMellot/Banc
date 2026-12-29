import { describe, expect, it } from 'vitest';

import type { ReviewLink, ReviewMovie } from './api';
import { receiving, stateOf, titleOf, warningsOf, worthRetrying } from './links';

const link = (more: Partial<ReviewLink> = {}): ReviewLink => ({
  id: 1,
  title: 'Pub',
  private: false,
  created_at: 0,
  expires_at: 100,
  cut_at: null,
  watched_at: null,
  watched_direct: false,
  comments: 0,
  unseen: 0,
  versions: [{ number: 1, path: 'Exports/a.mov', added_at: 0 }],
  ...more,
});
const movie = (more: Partial<ReviewMovie>): ReviewMovie => ({
  video: 'avc1.640028',
  sound: 'mp4a',
  width: 1920,
  height: 1080,
  rate: [25, 1],
  frames: 100,
  start_frame: null,
  drop_frame: false,
  ...more,
});

describe('links', () => {
  it('end at their date, or before when someone cuts them', () => {
    expect(stateOf(link(), 99)).toBe('open');
    expect(stateOf(link(), 100)).toBe('ended');
    expect(stateOf(link({ cut_at: 5 }), 10)).toBe('cut');
  });

  it('suggest a title without the folder nor the extension', () => {
    expect(titleOf('Exports/Client/Pub_30s_v3.mov')).toBe('Pub 30s v3');
    expect(titleOf('Exports/a.b.mp4')).toBe('a.b');
  });

  it('say what some viewers will miss', () => {
    expect(warningsOf(movie({}))).toEqual([]);
    expect(warningsOf(movie({ video: 'hvc1.2.4.L153.90' }))).toEqual(['links.warn_hevc']);
    const heavy = movie({ video: 'avc1.7A1029', sound: 'in24' });
    expect(warningsOf(heavy)).toEqual(['links.warn_profile', 'links.warn_sound']);
  });

  it('take another version while they are open', () => {
    const taken = [link(), link({ id: 2, cut_at: 1 }), link({ id: 3, expires_at: 1 })];
    expect(receiving(taken, 'Exports/b.mov', 50).map(({ id }) => id)).toEqual([1]);
    expect(receiving(taken, 'Exports/a.mov', 50)).toEqual([]);
  });
});

it('offers another try only when it can change the answer', () => {
  for (const code of ['depot_offline', 'review_not_at_depot', 'internal', '']) {
    expect(worthRetrying(code), code).toBe(true);
  }
  for (const code of ['review_prores', 'review_variable_rate', 'project_archived']) {
    expect(worthRetrying(code), code).toBe(false);
  }
});
