// Why a package could not be installed, in words. The agent reports the English
// text of its error (`InstallError` and `SyncError` in banc-agent), which stays
// on the page of the machine: a text that is not known here leads there.
import type { Message } from './agent';

const KNOWN: [RegExp, Message['key']][] = [
  [/^the installer ended with code (-?\d+)$/, 'failure.code'],
  [/^the installer (was stopped by the system|did not finish in time)$/, 'failure.unfinished'],
  [/already exists and was not installed by Banc$/, 'failure.conflict'],
  [/^(the archive is not usable: |this archive contains no font$)/, 'failure.archive'],
  [/^not enough free space$/, 'failure.space'],
  [/^the server does not have this file$/, 'failure.missing'],
  [/^the file received does not match the signed manifest$/, 'failure.damaged'],
];

export function failureText(error: string | null): Message {
  for (const [pattern, key] of KNOWN) {
    const found = pattern.exec(error ?? '');
    if (found) {
      return key === 'failure.code' ? { key, values: { code: found[1] ?? '' } } : { key };
    }
  }
  return { key: 'failure.other' };
}
