// What the admin overview puts in front of the admin: what needs a hand, and how far each
// machine is from the published manifest.
import type { BackupStatus, Machine, MachinePackages, ManifestView, Safety } from './api';

export type Severity = 'bad' | 'warn';

export type Attention =
  | { kind: 'no_admin_key'; severity: Severity }
  | { kind: 'unpublished'; severity: Severity }
  | { kind: 'refused'; severity: Severity; machine: string }
  | { kind: 'resolve_mismatch'; severity: Severity; machine: string; version: string }
  | { kind: 'failed'; severity: Severity; machine: string; package: string; error: string | null }
  | { kind: 'manual'; severity: Severity; machine: string; package: string }
  | { kind: 'backup_none' | 'backup_never' | 'backup_late'; severity: Severity }
  | { kind: 'backup_library'; severity: Severity }
  | { kind: 'damaged'; severity: Severity; count: number }
  | { kind: 'missing' | 'rush_alone' | 'alone' | 'unsure'; severity: Severity; count: number }
  | { kind: 'depot_silent' | 'disk_missing' | 'space_low'; severity: Severity; machine: string }
  | { kind: 'safety_unknown'; severity: Severity }
  | { kind: 'behind'; severity: Severity; machine: string; version: number | null };

/** Something can be lost today. */
const LOSS: Attention['kind'][] = [
  'no_admin_key',
  'backup_none',
  'backup_never',
  'backup_late',
  'backup_library',
  'damaged',
  'missing',
  'rush_alone',
  'alone',
];
/** Nobody can promise that nothing would be. */
const DOUBT: Attention['kind'][] = ['unsure', 'depot_silent', 'safety_unknown'];

export interface Verdict {
  answer: 'yes' | 'unknown' | 'no';
  why: Attention[];
  /** What needs a hand but puts no file at risk. */
  others: Attention[];
}

/** "Can I lose something today?" In doubt the answer is not "no". */
export function verdict(items: Attention[]): Verdict {
  const losses = items.filter((item) => LOSS.includes(item.kind));
  const doubts = items.filter((item) => DOUBT.includes(item.kind));
  return {
    answer: losses.length > 0 ? 'yes' : doubts.length > 0 ? 'unknown' : 'no',
    why: [...losses, ...doubts],
    others: items.filter((item) => !LOSS.includes(item.kind) && !DOUBT.includes(item.kind)),
  };
}

/** "12 %". Never "0 %" for something, nor "100 %" when something is left. */
export function share(part: number, total: number): string {
  if (total <= 0 || part <= 0) {
    return '0 %';
  }
  const percent = (part / total) * 100;
  if (percent < 1) {
    return '< 1 %';
  }
  return part < total && percent > 99 ? '> 99 %' : `${Math.round(percent)} %`;
}

/** How a machine stands against the packages it reported. */
export interface Compliance {
  /** Packages the machine must have: unavailable ones do not count. */
  total: number;
  installed: number;
  failed: number;
  pending: number;
  manual: number;
}

/** The machines that still count: revoked ones are left out. */
export function activeMachines(machines: Machine[]): Machine[] {
  return machines.filter((machine) => machine.revoked_at === null);
}

/** Sums up a machine's report. `null`: the machine has not reported yet. */
export function compliance(line: MachinePackages | undefined): Compliance | null {
  if (!line) {
    return null;
  }
  const summary: Compliance = { total: 0, installed: 0, failed: 0, pending: 0, manual: 0 };
  for (const item of line.report.packages) {
    if (item.state === 'unavailable') {
      continue;
    }
    summary.total += 1;
    summary[item.state] += 1;
  }
  return summary;
}

/**
 * Everything that needs the admin, worst first. A machine that is behind the published
 * manifest is only listed when nothing worse is said about it.
 */
export function attention(
  machines: Machine[],
  grid: MachinePackages[],
  manifest: ManifestView | null,
  hasAdminKey: boolean,
  backups: BackupStatus | null = null,
  /** `null`: the server could not say. `undefined`: not known yet. */
  safety?: Safety | null,
): Attention[] {
  const items: Attention[] = [];
  if (!hasAdminKey) {
    items.push({ kind: 'no_admin_key', severity: 'bad' });
  }
  if (backups) {
    items.push(...backupAttention(backups));
  }
  if (safety !== undefined) {
    items.push(...safetyAttention(safety, machines));
  }
  const published = manifest?.published?.version ?? null;
  for (const machine of activeMachines(machines)) {
    const line = grid.find((entry) => entry.machine_id === machine.id);
    if (!line) {
      continue;
    }
    const report = line.report;
    const before = items.length;
    if (report.refused !== null) {
      items.push({ kind: 'refused', severity: 'bad', machine: machine.name });
    }
    if (report.resolve_mismatch) {
      items.push({
        kind: 'resolve_mismatch',
        severity: 'bad',
        machine: machine.name,
        version: report.resolve_required ?? '',
      });
    }
    for (const item of report.packages) {
      if (item.state === 'failed') {
        items.push({
          kind: 'failed',
          severity: 'bad',
          machine: machine.name,
          package: item.id,
          error: item.error,
        });
      } else if (item.state === 'manual') {
        items.push({ kind: 'manual', severity: 'warn', machine: machine.name, package: item.id });
      }
    }
    const behind =
      published !== null &&
      (report.manifest_version === null || report.manifest_version < published);
    if (behind && items.length === before) {
      items.push({
        kind: 'behind',
        severity: 'warn',
        machine: machine.name,
        version: report.manifest_version,
      });
    }
  }
  if (manifest?.changed) {
    items.push({ kind: 'unpublished', severity: 'warn' });
  }
  return items.sort((a, b) => rank(a.severity) - rank(b.severity));
}

/** Without an admin key, the key itself is asked for: nothing more about backups. */
function backupAttention(status: BackupStatus): Attention[] {
  const items: Attention[] = [];
  if (status.alert === 'no_depot') {
    items.push({ kind: 'backup_none', severity: 'bad' });
  } else if (status.alert === 'late') {
    items.push({ kind: 'backup_late', severity: 'bad' });
  } else if (status.alert === 'never') {
    items.push({ kind: 'backup_never', severity: 'warn' });
  }
  if (status.last_good?.library.state === 'missing') {
    items.push({ kind: 'backup_library', severity: 'bad' });
  }
  // The others repair themselves.
  const count = status.damaged.filter((file) => !file.elsewhere).length;
  if (count > 0) {
    items.push({ kind: 'damaged', severity: 'bad', count });
  }
  return items;
}

/** The damaged files come with the backups, from the same check of the depot. */
function safetyAttention(safety: Safety | null, machines: Machine[]): Attention[] {
  if (!safety) {
    return [{ kind: 'safety_unknown', severity: 'warn' }];
  }
  const { missing, alone, alone_originals: rushes, unsure } = safety.total;
  const items: Attention[] = [
    { kind: 'missing', severity: 'bad', count: missing },
    { kind: 'rush_alone', severity: 'bad', count: rushes },
    { kind: 'alone', severity: 'bad', count: alone - rushes },
    { kind: 'unsure', severity: 'warn', count: unsure },
  ];
  const found = items.filter((item) => !('count' in item) || item.count > 0);
  for (const state of safety.machines) {
    const machine = machines.find((one) => one.id === state.id);
    if (!machine) {
      continue;
    }
    if (machine.role === 'depot' && state.silent) {
      found.push({ kind: 'depot_silent', severity: 'bad', machine: machine.name });
    }
    if (state.storage?.missing) {
      found.push({ kind: 'disk_missing', severity: 'warn', machine: machine.name });
    } else if (state.low) {
      const severity = machine.role === 'depot' ? 'bad' : 'warn';
      found.push({ kind: 'space_low', severity, machine: machine.name });
    }
  }
  return found;
}

function rank(severity: Severity): number {
  return severity === 'bad' ? 0 : 1;
}
