import { describe, expect, it } from 'vitest';

import type { Package } from './api';
import {
  buildsFor,
  firstAnswers,
  guess,
  isComplete,
  nameIn,
  packageOf,
  putInto,
  versionIn,
} from './guess';
import { blankBuild } from './manifest';

const stored = (name: string) => ({ blake3: 'ab'.repeat(32), size: 3, name });
const ALL = ['macos', 'windows', 'linux'];

describe('the version in a name', () => {
  it('is read when there is one', () => {
    expect(versionIn('polices-equipe-2.0.zip')).toBe('2.0');
    expect(versionIn('Glow_v3.zip')).toBe('3');
    expect(versionIn('Glow v3.1.4 Win64.exe')).toBe('3.1.4');
    expect(versionIn('Glow_2.1_Mac.pkg')).toBe('2.1');
    expect(versionIn('Sapphire-2025.03-Windows.msi')).toBe('2025.03');
    expect(versionIn('Team 1.2.cube')).toBe('1.2');
  });

  it('is not made up', () => {
    for (const name of [
      'Polices.zip',
      'Kodak 2383.cube',
      'Glow x86_64.zip',
      'Titres 4K.zip',
      'Glow 2.1 for Resolve 18.6.zip',
    ]) {
      expect(versionIn(name), name).toBeNull();
    }
  });
});

describe('the name of a software', () => {
  it('leaves the version and the system out', () => {
    expect(guess('polices-equipe-2.0.zip').id).toBe('polices-equipe');
    expect(guess('Glow v3.1.4 Win64.exe').id).toBe('glow');
    expect(guess('Glow_2.1_Mac.pkg').id).toBe('glow');
    expect(guess('Été.cube').id).toBe('ete');
    expect(guess('Kodak 2383.cube').id).toBe('kodak-2383');
  });

  it('is the whole name when nothing else is left', () => {
    expect(nameIn('1.0.zip')).toBe('1.0.zip');
  });
});

describe('what a file is', () => {
  it('follows from its extension', () => {
    expect(guess('Inter.otf')).toMatchObject({ content: 'font', systems: ALL, version: null });
    expect(guess('Team.cube').content).toBe('lut');
    expect(guess('Title.drfx').content).toBe('fusion_templates');
    expect(guess('tool.py').content).toBe('scripts');
    expect(guess('Plugin.pkg')).toMatchObject({
      installer: { os: 'macos', kind: 'pkg' },
      systems: ['macos'],
    });
  });

  it('follows from the names inside an archive', () => {
    expect(guess('a.zip', ['Inter/Inter.ttf', 'Inter/OFL.txt'])).toMatchObject({
      content: 'font',
      systems: ALL,
    });
    expect(guess('a.zip', ['Titres/Bas.setting', '__MACOSX/Titres/._Bas.py']).content).toBe(
      'fusion_templates',
    );
    expect(guess('a.zip', ['x/', 'x/Film.cube', 'x/lisez-moi.pdf']).content).toBe('lut');
  });

  it('gives a plugin the systems it was made for', () => {
    expect(
      guess('Glow.zip', [
        'Glow.ofx.bundle/Contents/MacOS/Glow.ofx',
        'Glow.ofx.bundle/Contents/Win64/Glow.ofx',
        'Glow.ofx.bundle/Contents/Resources/look.cube',
      ]),
    ).toMatchObject({ content: 'ofx', systems: ['macos', 'windows'] });
    expect(guess('Glow.zip', ['Glow.ofx.bundle/Contents/Info.plist'])).toMatchObject({
      content: 'ofx',
      systems: null,
    });
  });

  it('is asked when it cannot be known', () => {
    // It used to be a plugin, in version 1.0, for the three systems.
    expect(guess('Pack.zip')).toMatchObject({ content: null, systems: null, version: null });
    expect(guess('Pack.zip', ['lisez-moi.txt']).content).toBeNull();
    expect(guess('Pack.zip', ['a.ttf', 'b.cube']).content).toBeNull();
    expect(guess('Pack.zip', ['a.ttf', 'Glow.ofx.bundle/Contents/Win64/Glow.ofx'])).toMatchObject({
      content: null,
    });
    expect(guess('notice.pdf').content).toBeNull();
  });

  it('says that an installer is packed', () => {
    const found = guess('Glow 2.1.zip', ['Setup.exe', 'lut.cube']);
    expect(found).toMatchObject({ content: null, packed: true });
    expect(isComplete({ ...found, content: 'lut', systems: ['macos'] }, [])).toBe(false);
  });

  it('follows from the name of an archive that cannot be read', () => {
    expect(guess('Sony LUTs.zip')).toMatchObject({ content: 'lut', systems: ALL });
    expect(guess('Police.zip').content).toBe('font');
    expect(guess('Glow OFX Mac.zip')).toMatchObject({ content: 'ofx', systems: ['macos'] });
    expect(guess('Glow OFX.zip').systems).toBeNull();
    // "Salut" is not a LUT.
    expect(guess('Salut.zip').content).toBeNull();
  });
});

describe('a file that joins the team', () => {
  it('needs no question when everything is known', () => {
    const found = guess('polices-equipe-2.0.zip', ['Inter.ttf']);
    expect(isComplete(found, [])).toBe(true);
    expect(isComplete(found, ['polices-equipe'])).toBe(false);
    expect(isComplete(guess('Inter.ttf'), [])).toBe(false);
    const builds = buildsFor(stored('polices-equipe-2.0.zip'), found, firstAnswers(found))!;
    expect(packageOf(firstAnswers(found), builds, [])).toMatchObject({
      id: 'polices-equipe',
      version: '2.0',
      required: true,
    });
    expect(builds.map((build) => build.os)).toEqual(ALL);
    expect(builds[0]).toMatchObject({ kind: 'font', place: null });
  });

  it('has no variant before the answers', () => {
    const found = guess('Pack.zip');
    const answers = firstAnswers(found);
    expect(buildsFor(stored('Pack.zip'), found, answers)).toBeNull();
    expect(buildsFor(stored('Pack.zip'), found, { ...answers, content: 'ofx' })).toBeNull();
    const builds = buildsFor(stored('Pack.zip'), found, {
      ...answers,
      content: 'ofx',
      systems: ['linux', 'macos'],
    });
    expect(builds?.map((build) => [build.os, build.place])).toEqual([
      ['macos', 'ofx'],
      ['linux', 'ofx'],
    ]);
  });

  it('brings a new version to the package it belongs to', () => {
    const item: Package = {
      id: 'glow',
      version: '2.0',
      required: false,
      builds: [
        {
          ...blankBuild('windows'),
          kind: 'exe',
          place: null,
          file: stored('old.exe'),
          args: ['/S'],
          detect: [{ type: 'ofx_bundle', name: 'Glow.ofx.bundle', version: '2.0' }],
        },
      ],
    };
    const windows = guess('Glow 2.1.exe');
    const next = putInto(
      item,
      buildsFor(stored('Glow 2.1.exe'), windows, firstAnswers(windows))!,
      ' 2.1 ',
    );
    expect(next).toMatchObject({ id: 'glow', version: '2.1', required: false });
    expect(next.builds).toHaveLength(1);
    expect(next.builds[0]).toMatchObject({ args: ['/S'], file: { name: 'Glow 2.1.exe' } });
    expect(next.builds[0]?.detect).toEqual([
      { type: 'ofx_bundle', name: 'Glow.ofx.bundle', version: '2.1' },
    ]);
    expect(item.version).toBe('2.0');

    const mac = guess('Glow 2.1.pkg');
    const both = putInto(next, buildsFor(stored('Glow 2.1.pkg'), mac, firstAnswers(mac))!, '2.1');
    expect(both.builds.map((build) => build.os)).toEqual(['windows', 'macos']);

    const zip = guess('Glow 2.2.zip', ['Glow.ofx.bundle/Contents/Win64/Glow.ofx']);
    const copied = putInto(both, buildsFor(stored('Glow 2.2.zip'), zip, firstAnswers(zip))!, '2.2');
    expect(copied.builds.map((build) => [build.os, build.kind])).toEqual([
      ['macos', 'pkg'],
      ['windows', 'copy'],
    ]);
  });
});
