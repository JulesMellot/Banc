import { invoke } from '@tauri-apps/api/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { Commands } from './agent';
import { joinTeam, type JoinStep } from './join';
import { rehearsal } from './replay';
import { joinSteps } from './stage';

// The only door to the workstation: the demonstration must never open it.
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const now = () => Promise.resolve();

describe('the first launch played again', () => {
  beforeEach(() => vi.mocked(invoke).mockReset());

  it('goes through every step, up to the team', async () => {
    const banc = rehearsal(now);
    const link = await banc.copiedInvitation();
    expect(await banc.readLink(link!)).toMatchObject({ server: 'banc.example' });

    const seen: JoinStep[] = [];
    const wish = { link: link!, name: 'Ma station' };
    const { status, joined } = await joinTeam(banc, wish, (step) => seen.push(step), now);
    expect(joined).toBe(true);
    expect(status.enrollment?.name).toBe('Ma station');
    expect(seen).toEqual(['installing', 'starting', 'joining']);
    expect(joinSteps(true, seen, joined).map(({ state }) => state)).toEqual([
      'done',
      'done',
      'done',
    ]);
    expect(invoke).not.toHaveBeenCalled();
  });

  it('starts from the beginning each time', async () => {
    await rehearsal(now).installAgent();
    expect(await rehearsal(now).agentInstalled()).toBe(false);
  });

  it('answers what was typed by hand without reading it', async () => {
    const banc = rehearsal(now);
    expect(await banc.keepInvitation('banc://join?real', 'key')).toBe(
      await banc.copiedInvitation(),
    );
  });

  it('has no way to the workstation, whatever is asked', async () => {
    const banc = rehearsal(now);
    const refused: string[] = [];
    for (const name of Object.keys(banc) as (keyof Commands)[]) {
      const command = banc[name] as (...args: unknown[]) => Promise<unknown>;
      await command({}, {}, {}, {}, {}).catch(() => refused.push(name));
    }
    expect(invoke).not.toHaveBeenCalled();
    // What changes something is refused, not only ignored.
    expect(refused).toEqual(
      expect.arrayContaining([
        'forgetInvitation',
        'installUpdate',
        'adminKeyGenerate',
        'manifestPublish',
        'eraseConfirm',
        'shootCard',
        'checkCards',
      ]),
    );
  });
});
