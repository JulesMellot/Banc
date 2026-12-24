import { describe, expect, it } from 'vitest';

import { failureText } from './failure';

describe('why a package could not be installed', () => {
  it('keeps the code of the installer', () => {
    const said = failureText('the installer ended with code -3');
    expect(said).toEqual({ key: 'failure.code', values: { code: '-3' } });
  });

  it('knows the errors a person can do something about', () => {
    const keys = [
      'the installer did not finish in time',
      '`Glow.ofx.bundle` already exists and was not installed by Banc',
      'the archive is not usable: bad header',
      'this archive contains no font',
      'not enough free space',
      'the server does not have this file',
      'the file received does not match the signed manifest',
    ].map((error) => failureText(error).key);
    expect(keys).toEqual([
      'failure.unfinished',
      'failure.conflict',
      'failure.archive',
      'failure.archive',
      'failure.space',
      'failure.missing',
      'failure.damaged',
    ]);
  });

  it('leads to the details for anything else', () => {
    for (const error of [null, '', 'permission denied (os error 13)']) {
      expect(failureText(error)).toEqual({ key: 'failure.other' });
    }
  });
});
