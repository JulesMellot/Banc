// The first launch played again, for an admin who wants to see it. Its answers
// are invented here: nothing of it can reach the service, the clipboard or the
// server.
import { CommandError, commands, type AgentStatus, type Commands } from './agent';

/** What the demonstration shows, under names that only exist here. */
const LINK = 'https://banc.example/#demo';
const SERVER = 'banc.example';
const STATION = 'Station 4';

/** Long enough to read each step. */
const STEP_MS = 1300;
const pause = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));

/** A workstation without Banc, which installs it, starts it, then joins. */
export function rehearsal(sleep: (ms: number) => Promise<void> = pause): Commands {
  /** The service: not there, starting, or answering. */
  let service: 'missing' | 'starting' | 'ready' = 'missing';
  const status = (name: string | null): AgentStatus => ({
    version: '1.0.0',
    inventory: { hostname: STATION, os_version: '', resolve: null },
    enrollment:
      name === null
        ? null
        : {
            server: SERVER,
            machine_id: 0,
            name,
            machine_role: 'workstation',
            person_role: 'editor',
            admin_fingerprint: '',
            connection: 'connected',
          },
  });

  const answers: Record<string, (args: Record<string, unknown>) => Promise<unknown>> = {
    hostname: async () => STATION,
    copied_invitation: async () => LINK,
    keep_invitation: async () => LINK,
    read_link: async () => ({ server: SERVER, fingerprint: 'demo-demo-demo-demo' }),
    agent_installed: async () => service !== 'missing',
    install_agent: async () => {
      await sleep(STEP_MS);
      service = 'starting';
    },
    agent_status: async () => {
      if (service === 'ready') return status(null);
      if (service === 'starting') service = 'ready';
      throw new CommandError('agent_unreachable', 'the demonstration has no service yet');
    },
    enroll: async ({ name }) => {
      await sleep(STEP_MS);
      return status(String(name));
    },
  };

  // The real client, on a line that leads nowhere else than to these answers.
  return commands(async <T>(command: string, args: Record<string, unknown> = {}) => {
    const answer = answers[command];
    if (!answer) {
      throw new CommandError('unknown', `${command} is not part of the demonstration`);
    }
    return (await answer(args)) as T;
  });
}
