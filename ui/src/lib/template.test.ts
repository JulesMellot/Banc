import { describe, expect, it } from 'vitest';
import { draftOf, emptyDraft, sizeOf, toSave } from './template';

describe('a project template', () => {
  it('names the usual sizes', () => {
    expect(sizeOf({ width: 3840, height: 2160 })).toBe('uhd');
    expect(sizeOf({ width: 1080, height: 1920 })).toBe('vertical');
    expect(sizeOf({ width: 1998, height: 1080 })).toBeUndefined();
  });

  it('saves only what its color management has', () => {
    const draft = { ...emptyDraft(), name: ' Pub ' };
    draft.color = 'davinci_yrgb_color_managed';
    draft.details = { input: 'sony_slog3', output: 'rec709_gamma24', tone_mapping: 'davinci' };
    expect(toSave(draft).details).toEqual(draft.details);
    draft.color = 'davinci_yrgb';
    expect(toSave(draft)).toMatchObject({ name: 'Pub', details: { output: 'rec709_gamma24' } });
    expect(toSave(draft).details).not.toHaveProperty('input');
    draft.color = 'aces_cct';
    expect(toSave(draft).details).toEqual({});
  });

  it('leaves out what was not chosen', () => {
    const draft = { ...emptyDraft(), details: { timeline: undefined } };
    expect(toSave(draft).details).toEqual({});
    expect(toSave(draft)).not.toHaveProperty('scaling');
  });

  it('reads a template of an older server', () => {
    const { details, ...old } = toSave({ ...emptyDraft(), name: 'Pub' });
    expect(details).toEqual({});
    expect(toSave(draftOf({ id: 1, ...old }))).toEqual({ ...old, details: {} });
  });
});
