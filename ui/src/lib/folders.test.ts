import { describe, expect, it } from 'vitest';

import known from '../../../crates/banc-proto/tests/folders.json';
import {
  cardNumber,
  classOf,
  exportName,
  FOLDERS,
  foldersOf,
  isNearExports,
  isSound,
  misplacedExport,
  type Layout,
} from './folders';

describe('the folders of a project', () => {
  it('have the names that the agent and the server give them', () => {
    const layouts = known.folders.map(({ layout, ...names }) => [layout, names]);
    expect(Object.fromEntries(layouts)).toEqual(FOLDERS);
  });

  it.each(known.paths)('$layout $path is $class', ({ layout, path, class: wanted, ...more }) => {
    expect(classOf(layout as Layout, path)).toBe(wanted);
    expect(misplacedExport(layout as Layout, path)).toBe('belongs' in more ? more.belongs : null);
  });

  it('are the first ones when nothing is said', () => {
    expect(foldersOf({}).exports).toBe('Exports');
    expect(foldersOf({ layout: 'numbered' }).exports).toBe('05_EXPORTS');
  });

  it('tells a folder next to the one of the exports', () => {
    expect(isNearExports('classic', 'Export')).toBe(true);
    expect(isNearExports('classic', 'exports')).toBe(false);
    expect(isNearExports('classic', 'Media')).toBe(false);
    expect(isNearExports('numbered', 'Export')).toBe(false);
  });

  it('are left out of the name of an export', () => {
    expect(exportName('Exports/client/v1.mov')).toBe('client/v1.mov');
    expect(exportName('05_EXPORTS/v1.mov')).toBe('v1.mov');
  });

  it('are read in both layouts', () => {
    expect(isSound('Audio/Voix')).toBe(true);
    expect(isSound('02_AUDIO/MUSIC')).toBe(true);
    expect(isSound('Graphics/Audio')).toBe(false);
    expect(cardNumber('Rushes/D03/CamA/Carte02')).toBe('02');
    expect(cardNumber('01_RUSHES/D03/CAM_A/CARD_12')).toBe('12');
    expect(cardNumber('Rushes/D03/CamA')).toBeNull();
  });
});
