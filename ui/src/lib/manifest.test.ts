import { describe, expect, it } from 'vitest';

import type { PackageBuild } from './api';
import fr from './i18n/fr.json';
import {
  blankBuild,
  fileSize,
  foundKey,
  kindsFor,
  mayInstallResolve,
  packageId,
  parseArgs,
  readResolveName,
  resolveBuild,
  stateKey,
  tidyBuild,
} from './manifest';

const file = { blake3: 'ab'.repeat(32), size: 3, name: 'plugin.zip' };

describe('manifest editing', () => {
  it('offers the installers of each system', () => {
    expect(kindsFor('macos')).toContain('pkg');
    expect(kindsFor('macos')).not.toContain('msi');
    expect(kindsFor('windows')).toContain('exe');
    expect(kindsFor('linux')).toContain('deb');
  });

  it('keeps a place for a copy only', () => {
    const font = tidyBuild({ ...blankBuild(), kind: 'font', file });
    expect(font.place).toBeNull();
    expect(font.file).toEqual(file);
    expect(tidyBuild({ ...blankBuild(), place: null }).place).toBe('ofx');
  });

  it('a manual package has instructions and no file', () => {
    const manual = tidyBuild({ ...blankBuild(), kind: 'manual', file });
    expect(manual.file).toBeNull();
    expect(manual.instructions).toBe('');
  });

  it('keeps arguments for the installers that take them', () => {
    const exe: PackageBuild = { ...blankBuild('windows'), kind: 'exe', args: ['/S'] };
    expect(tidyBuild(exe).args).toEqual(['/S']);
    expect(tidyBuild({ ...exe, kind: 'msi' }).args).toEqual([]);
  });

  it('falls back when the system changes', () => {
    const moved = tidyBuild({ ...blankBuild('windows'), kind: 'msi', os: 'macos' });
    expect(moved.kind).toBe('copy');
    expect(moved.place).toBe('ofx');
  });

  it('reads arguments typed on one line', () => {
    expect(parseArgs('  /S   /NORESTART ')).toEqual(['/S', '/NORESTART']);
    expect(parseArgs('')).toEqual([]);
  });

  it('makes identifiers the server accepts', () => {
    expect(packageId('4_SGamut3CineSLog3_To_Cine+709.cube', [])).toBe(
      '4-sgamut3cineslog3-to-cine-709',
    );
    expect(packageId('Étalonnage été.cube', [])).toBe('etalonnage-ete');
    expect(packageId('___.cube', [])).toBe('logiciel');
    expect(packageId('a.cube', ['a', 'a-2'])).toBe('a-3');
    expect(packageId(`${'x'.repeat(200)}.cube`, []).length).toBeLessThanOrEqual(64);
  });

  it('recognises an installer of Resolve by its name', () => {
    expect(readResolveName('DaVinci_Resolve_Studio_21.1.2_Windows.zip')).toEqual({
      os: 'windows',
      version: '21.1.2',
    });
    expect(readResolveName('DaVinci_Resolve_21.1_Mac.dmg')?.os).toBe('macos');
    expect(readResolveName('DaVinci_Resolve_Studio_20.0b2_Linux.run')).toEqual({
      os: 'linux',
      version: '20.0',
    });
    for (const other of ['Resolve LUTs 21.1_Mac.zip', 'DaVinci_Resolve_21.1_Linux.exe', 'a.zip']) {
      expect(readResolveName(other), other).toBeNull();
    }
  });

  it('installs Resolve with the installer of each system', () => {
    const zip = { ...file, name: 'Resolve.zip' };
    expect(resolveBuild('macos', zip)).toMatchObject({ kind: 'pkg', args: [], place: null });
    expect(resolveBuild('windows', zip)).toMatchObject({ kind: 'exe', file: zip });
    expect(resolveBuild('windows', zip).args).toContain('/noreboot');
    expect(resolveBuild('windows', { ...file, name: 'R.msi' })).toMatchObject({
      kind: 'msi',
      args: [],
    });
    expect(resolveBuild('linux', zip).kind).toBe('run');
    expect(mayInstallResolve('linux', 'R.dmg')).toBe(false);
    expect(mayInstallResolve('macos', 'R.DMG')).toBe(true);
  });

  it('writes sizes the French way', () => {
    expect(fileSize(512)).toBe('512 o');
    expect(fileSize(1536)).toBe('1,5 Ko');
    expect(fileSize(5 * 1024 * 1024 * 1024)).toBe('5 Go');
    expect(fileSize(212.4 * 1024 ** 3)).toBe('212 Go');
    expect(fileSize(1015 * 1024 ** 3)).toBe('1 To');
  });
});

describe('the state of a package', () => {
  it('never calls a package installed when it was found otherwise', () => {
    expect(stateKey('installed', 'right')).toBe('package_found.right');
    expect(stateKey('installed', undefined)).toBe('package_state.installed');
    expect(foundKey('right')).toBeNull();
    expect(foundKey('missing')).toBeNull();
    for (const found of ['other_version', 'unreadable', 'partial'] as const) {
      expect(stateKey('pending', found)).toBe('package_state.pending');
      expect(fr).toHaveProperty([foundKey(found) ?? '']);
    }
  });
});
