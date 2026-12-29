import { describe, expect, it } from 'vitest';

import known from '../../../crates/banc-agent/tests/find.json';
import {
  factLines,
  fileHere,
  fileName,
  find,
  folderName,
  noPicture,
  noted,
  pictures,
  toFetch,
  type Clip,
  type ClipFacts,
} from './find';

const clip = (more: Partial<Clip> = {}): Clip => ({
  path: '01_RUSHES/D03/CAM_A/CARD_02/A001.braw',
  size: 10,
  here: false,
  proxy: null,
  proxy_here: false,
  good: false,
  note: '',
  facts: {},
  text: '',
  time: null,
  ...more,
});
const PROXY = '01_RUSHES/D03/CAM_A/CARD_02/Proxy/A001.mp4';

describe('what was typed', () => {
  const clips = Object.entries(known.clips).map(([name, { text, time }]) => ({
    name,
    text,
    time: time as [number, number] | null,
  }));

  it.each(known.queries)('"$typed" finds $finds', ({ typed, finds }) => {
    expect(find(clips, typed).map(({ name }) => name)).toEqual(finds);
  });

  it('is compared to tens of thousands of clips at once', () => {
    const { text } = known.clips.interview;
    const many = Array.from({ length: 50_000 }, (_, n) => ({
      text: `${text} n${n}.`,
      time: [n, n + 10] as [number, number],
    }));
    const start = performance.now();
    expect(find(many, 'd3 iso800 n49999.')).toHaveLength(1);
    // Far more than it takes: a busy machine is not a failure.
    expect(performance.now() - start).toBeLessThan(1000);
  });
});

describe('the picture of a clip', () => {
  it('comes from the proxy, then from the rush', () => {
    const rush = '01_RUSHES/A001.MOV';
    expect(pictures(clip({ path: rush, here: true, proxy: PROXY, proxy_here: true }))).toEqual([
      PROXY,
      rush,
    ]);
    expect(pictures(clip({ here: true, proxy: PROXY, proxy_here: true }))).toEqual([PROXY]);
    expect(pictures(clip({ path: PROXY, here: true, proxy: PROXY, proxy_here: true }))).toEqual([
      PROXY,
    ]);
    expect(pictures(clip({ proxy: PROXY }))).toEqual([]);
  });

  it('is missing for a reason', () => {
    expect(noPicture(clip()).key).toBe('find.why.away');
    expect(noPicture(clip({ here: true }))).toEqual({
      key: 'find.why.format',
      values: { format: 'BRAW' },
    });
    expect(noPicture(clip({ proxy: PROXY, proxy_here: true })).key).toBe('find.why.failed');
    expect(noPicture(clip({ proxy: 'a/Proxy/b.mxf', proxy_here: true })).key).toBe(
      'find.why.failed',
    );
  });

  it('is fetched as a proxy when the team has one', () => {
    expect(toFetch(clip({ proxy: PROXY }))).toEqual({ path: PROXY, proxy: true });
    expect(toFetch(clip({ here: true, proxy: PROXY }))).toEqual({ path: PROXY, proxy: true });
    expect(toFetch(clip())).toEqual({ path: clip().path, proxy: false });
    expect(toFetch(clip({ here: true }))).toBeNull();
    expect(toFetch(clip({ proxy: PROXY, proxy_here: true }))).toBeNull();
  });

  it('has a file to show only if one is here', () => {
    expect(fileHere(clip())).toBeNull();
    expect(fileHere(clip({ proxy: PROXY, proxy_here: true }))).toBe(PROXY);
    expect(fileHere(clip({ here: true, proxy: PROXY, proxy_here: true }))).toBe(clip().path);
  });
});

describe('the lines of a clip', () => {
  it('name its place', () => {
    expect(fileName(PROXY)).toBe('A001.mp4');
    expect(folderName(PROXY)).toBe('D03 / CAM_A / CARD_02');
    expect(folderName('Rushes/A001.mov')).toBe('');
  });

  it('say what the camera wrote, and nothing else', () => {
    expect(factLines({}, 'fr')).toEqual([]);
    const facts = known.clips.interview.facts as ClipFacts;
    const lines = Object.fromEntries(factLines(facts, 'fr').map((one) => [one.label, one.parts]));
    expect(lines['find.fact.camera']).toEqual(['Sony ILME-FX6V']);
    expect(lines['find.fact.scene']).toEqual(['12 / 3']);
    expect(lines['find.fact.length']).toEqual(['0:30']);
    expect(lines['find.fact.iris']).toEqual(['f/2,8']);
    expect(lines['find.fact.picture']).toEqual([
      '3840 × 2160',
      { key: 'find.rate', values: { rate: '25' } },
    ]);
    expect(lines['find.fact.lens']).toBeUndefined();
  });

  it('name the maker once', () => {
    const [line] = factLines({ make: 'Canon', model: 'Canon EOS C70' }, 'en');
    expect(line?.parts).toEqual(['Canon EOS C70']);
  });

  it('say a slow motion', () => {
    const facts = { rate: { num: 25, den: 1 }, sensor_rate: { num: 100, den: 1 } };
    expect(factLines(facts, 'en')[0]?.parts).toEqual([
      { key: 'find.rate', values: { rate: '25' } },
      { key: 'find.filmed_at', values: { rate: '100' } },
    ]);
  });
});

describe('what a person says of a clip', () => {
  it('is found at once, and what they said before is not', () => {
    const first = noted(clip({ text: 'a001.mov ' }), { good: true, note: 'Son à refaire' });
    expect([first.good, find([first], 'REFAIRE').length]).toEqual([true, 1]);
    const then = noted(first, { good: false, note: '' });
    expect([then.text, find([then], 'refaire').length]).toEqual(['a001.mov ', 0]);
  });
});
