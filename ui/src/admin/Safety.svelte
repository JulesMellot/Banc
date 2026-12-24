<script lang="ts">
  // "Can I lose something today?": the answer, why, then the details.
  import type { Snippet } from 'svelte';

  import type { BackupStatus, CopyCounts, ExposedFile, Machine, Safety } from '../lib/api';
  import { relativeTime } from '../lib/format';
  import { t, type MessageKey } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import type { Attention, Verdict } from '../lib/overview';

  let {
    safety,
    verdict,
    backups,
    machines,
    now,
    reason,
    onMore,
  }: {
    /** `undefined`: on its way. `null`: the server could not say. */
    safety: Safety | null | undefined;
    verdict: Verdict;
    backups: BackupStatus | null;
    machines: Machine[];
    now: number;
    reason: Snippet<[Attention]>;
    onMore: () => Promise<void>;
  } = $props();

  const SHOWN = 8;
  const LEVELS = [0, 1, 2, 3] as const;
  let every = $state(false);
  let busy = $state(false);

  const answer = $derived(safety === undefined && verdict.answer === 'no' ? null : verdict.answer);
  const used = $derived(safety?.projects.filter((project) => project.files > 0) ?? []);
  const day = new Intl.DateTimeFormat('fr-FR', { dateStyle: 'long' });

  function machine(id: number, key: 'safety.held_by' | 'safety.machine_seen'): string {
    const found = machines.find((one) => one.id === id);
    // The list of machines may have failed on its own: that says nothing about this one.
    const seen = !found
      ? t('safety.seen_unknown')
      : found.online
        ? t('safety.seen_online')
        : found.last_seen_at
          ? t('safety.seen', { when: relativeTime(found.last_seen_at, now) })
          : t('safety.never_seen');
    const name = found?.name ?? t('safety.machine_number', { id });
    return t(key, { machine: name, name, seen });
  }

  function holders(file: ExposedFile): string {
    if (file.machines.length === 0) {
      return t('safety.nobody');
    }
    if (file.standing === 'alone') {
      return machine(file.machines[0]!, 'safety.held_by');
    }
    const names = file.machines.map((id) => machine(id, 'safety.machine_seen'));
    return t('safety.said_by', { machines: names.join(', ') });
  }

  function risks(counts: CopyCounts): string[] {
    const lines: [MessageKey, number][] = [
      ['safety.project_lost', counts.missing + counts.damaged],
      ['safety.project_rushes', counts.alone_originals],
      ['safety.project_alone', counts.alone - counts.alone_originals],
      ['safety.project_unsure', counts.unsure],
    ];
    return lines.filter(([, count]) => count > 0).map(([key, count]) => t(key, { count }));
  }

  async function more() {
    busy = true;
    await onMore();
    busy = false;
  }
</script>

<section class="answer {answer ?? 'loading'}">
  <h2>{t('safety.question')}</h2>
  <p class="word" aria-live="polite">
    {answer ? t(`safety.answer.${answer}`) : t('safety.loading')}
  </p>
  {#if answer === 'no'}
    <p>{t(safety?.total.files === 0 ? 'safety.no_files' : 'safety.no_detail')}</p>
  {:else if verdict.why.length > 0}
    <ul>
      {#each verdict.why as item, index (index)}
        {@render reason(item)}
      {/each}
    </ul>
  {/if}
  <div class="known">
    <p>{t('safety.known')}</p>
    {#if backups?.last_good}
      <p>{t('safety.backup', { when: relativeTime(backups.last_good.made_at, now) })}</p>
    {/if}
    {#if backups && backups.checks.never > 0}
      <p>
        {t('safety.checking', { count: backups.checks.never, total: backups.checks.files })}
      </p>
    {:else if backups?.checks.oldest}
      <p>
        {t('safety.checked', { date: day.format(new Date(backups.checks.oldest * 1000)) })}
      </p>
    {/if}
  </div>
</section>

{#if safety && safety.files.length > 0}
  <section>
    <h2>{t('safety.files')}</h2>
    <p class="muted">{t('safety.files_help')}</p>
    <ul class="files">
      {#each safety.files as file, index (index)}
        <li>
          <span class="pill {file.standing === 'unsure' ? 'warn' : 'bad'}">
            {t(`safety.standing.${file.standing}`)}
          </span>
          <span class="file">
            <strong>{file.path ?? t('safety.version', { number: file.version ?? 0 })}</strong>
            <small>
              {safety.projects.find((project) => project.id === file.project)?.name}
              {#if file.original}· {t('safety.rush')}{/if}
              · {fileSize(file.size)}
            </small>
            <small>{holders(file)}</small>
          </span>
        </li>
      {/each}
    </ul>
    {#if safety.next}
      <button class="small" onclick={more} disabled={busy}>{t('safety.more')}</button>
    {/if}
  </section>
{/if}

{#if used.length > 0}
  <section>
    <h2>{t('safety.projects')}</h2>
    <p class="muted">{t('safety.projects_help')}</p>
    <p class="legend">
      {#each LEVELS as level (level)}
        <span><i class="c{level}"></i>{t(`safety.copies.${level}`)}</span>
      {/each}
    </p>
    <div class="scroll">
      <table>
        <thead>
          <tr>
            <th>{t('safety.project')}</th>
            <th>{t('safety.contents')}</th>
            <th>{t('safety.copies')}</th>
            <th>{t('safety.at_risk')}</th>
          </tr>
        </thead>
        <tbody>
          {#each every ? used : used.slice(0, SHOWN) as project (project.id)}
            {@const lines = risks(project)}
            <tr>
              <td class="name">{project.name}</td>
              <td>{project.files}</td>
              <td>
                <span
                  class="bar"
                  role="img"
                  aria-label={LEVELS.map(
                    (level) => `${t(`safety.copies.${level}`)} : ${project.copies[level]}`,
                  ).join(', ')}
                >
                  {#each LEVELS as level (level)}
                    {#if project.copies[level] > 0}
                      <span
                        class="c{level}"
                        style:flex-grow={project.copies[level]}
                        title="{t(`safety.copies.${level}`)} : {project.copies[level]}"
                      ></span>
                    {/if}
                  {/each}
                </span>
              </td>
              <td>
                {#each lines as line (line)}
                  <div>{line}</div>
                {:else}
                  <span class="muted">{t('safety.project_ok')}</span>
                {/each}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    {#if !every && used.length > SHOWN}
      <button class="small" onclick={() => (every = true)}>
        {t('safety.all_projects', { count: used.length })}
      </button>
    {/if}
  </section>
{/if}

<style>
  .answer {
    border-left: 5px solid var(--border-strong);
  }
  .answer.yes {
    border-left-color: var(--bad);
  }
  .answer.unknown {
    border-left-color: var(--warn);
  }
  .answer.no {
    border-left-color: var(--ok);
  }
  .answer h2 {
    margin-bottom: 0.1rem;
  }
  .word {
    margin-bottom: 0.5rem;
    font-size: 1.8rem;
    font-weight: 700;
    line-height: 1.25;
  }
  .yes .word {
    color: var(--bad);
  }
  .unknown .word {
    color: var(--warn);
  }
  .no .word {
    color: var(--ok);
  }
  .loading .word {
    font-size: 1.1rem;
    font-weight: 500;
    color: var(--text-2);
  }
  .known {
    margin-top: 0.75rem;
    font-size: 0.9rem;
    color: var(--text-2);
  }
  .known p {
    margin: 0 0 0.25rem;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .files {
    margin-bottom: 0.75rem;
  }
  .files li {
    display: flex;
    align-items: flex-start;
    gap: 0.75rem;
    padding: 0.6rem 0;
    border-top: 1px solid var(--border);
  }
  .files li:first-child {
    border-top: none;
  }
  .files .pill {
    flex: none;
  }
  .file {
    flex: 1;
    min-width: 0;
    display: grid;
    overflow-wrap: anywhere;
  }
  .scroll {
    overflow-x: auto;
    margin-bottom: 0.75rem;
  }
  .name {
    min-width: 8rem;
    overflow-wrap: anywhere;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem 1rem;
    font-size: 0.85rem;
    color: var(--text-2);
  }
  .legend i {
    display: inline-block;
    width: 0.65rem;
    height: 0.65rem;
    margin-right: 0.35rem;
    border-radius: 2px;
  }
  .bar {
    display: flex;
    gap: 2px;
    width: 10rem;
    height: 8px;
    border-radius: 999px;
    overflow: hidden;
  }
  .bar span {
    flex-basis: 0;
    min-width: 3px;
  }
  .c0 {
    background: var(--bad);
  }
  .c1 {
    background: var(--warn);
  }
  .c2 {
    background: color-mix(in srgb, var(--ok) 55%, var(--surface));
  }
  .c3 {
    background: var(--ok);
  }
  @media (max-width: 40rem) {
    .files li {
      flex-direction: column;
      gap: 0.3rem;
    }
    /* One project under the other: what is at risk must not be a scroll away. */
    thead {
      display: none;
    }
    tbody tr {
      display: grid;
      grid-template-columns: 1fr auto;
      gap: 0.35rem 0.75rem;
      padding: 0.6rem 0;
      border-top: 1px solid var(--border);
    }
    td {
      padding: 0;
      border: none;
    }
    td:nth-child(n + 3) {
      grid-column: 1 / -1;
    }
    .bar {
      width: 100%;
    }
  }
</style>
