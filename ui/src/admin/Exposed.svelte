<!--
  The files that a single failure would lose, those left to the NAS on purpose, and the
  copies of each project.
-->
<script lang="ts">
  import type { CopyCounts, ExposedFile } from '../lib/api';
  import { t, type MessageKey } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { whenText } from '../lib/when';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  const SHOWN = 8;
  const LEVELS = [0, 1, 2, 3] as const;
  let every = $state(false);
  let busy = $state(false);

  const safety = $derived(team.safety);
  const exposed = $derived(safety?.files.filter((file) => file.standing !== 'offloaded') ?? []);
  // The server gives them last.
  const chosen = $derived(safety?.files.filter((file) => file.standing === 'offloaded') ?? []);
  const used = $derived(safety?.projects.filter((project) => project.files > 0) ?? []);

  function machine(id: number, key: 'safety.held_by' | 'safety.machine_seen'): string {
    const found = team.machines.find((one) => one.id === id);
    // The list of machines may have failed on its own: that says nothing about this one.
    const seen = !found
      ? t('safety.seen_unknown')
      : found.online
        ? t('safety.seen_online')
        : found.last_seen_at
          ? t('safety.seen', { when: whenText(found.last_seen_at, team.now) })
          : t('safety.never_seen');
    const name = found?.name ?? t('safety.machine_number', { id });
    return t(key, { name, seen });
  }

  function holders(file: ExposedFile): string {
    if (file.machines.length === 0) {
      return t('safety.nobody');
    }
    if (file.standing === 'alone' || file.standing === 'offloaded') {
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
    return lines.filter(([, n]) => n > 0).map(([key, n]) => t(key, { n }));
  }

  const copies = (counts: CopyCounts, level: (typeof LEVELS)[number]) =>
    `${t(`safety.copies.${level}`)} : ${counts.copies[level]}`;

  const toneOf = (file: ExposedFile) =>
    file.standing === 'offloaded' ? 'muted' : file.standing === 'unsure' ? 'warn' : 'bad';

  async function more() {
    busy = true;
    await team.moreFiles();
    busy = false;
  }
</script>

{#snippet list(files: ExposedFile[])}
  <table class="lines">
    <thead>
      <tr>
        <th>{t('media.files')}</th>
        <th>{t('safety.where')}</th>
        <th class="n">{t('media.size')}</th>
      </tr>
    </thead>
    <tbody>
      {#each files as file, index (index)}
        <tr>
          <td class="file">
            <strong>{file.path ?? t('safety.version', { number: file.version ?? 0 })}</strong>
            <br /><small>
              {safety?.projects.find((project) => project.id === file.project)?.name}
              {#if file.original}· {t('safety.rush')}{/if}
            </small>
          </td>
          <td>
            <span class={toneOf(file)}>
              {t(`safety.standing.${file.standing}`)}
            </span>
            <br /><small>{holders(file)}</small>
          </td>
          <td class="n muted">{fileSize(file.size)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{/snippet}

<Head
  title={t('safety.files')}
  intro={exposed.length > 0 ? t('safety.files_help') : undefined}
  back={{ page: 'home', text: t('nav.home') }}
/>

{#if safety === undefined}
  <p class="muted" aria-live="polite">{t('home.loading')}</p>
{:else if safety === null}
  <p role="alert">{t('attention.safety_unknown')}</p>
{:else}
  {#if exposed.length === 0}
    <p class="muted">{t('safety.none')}</p>
  {:else}
    {@render list(exposed)}
  {/if}
  {#if safety.total.offloaded > 0}
    <h2 class="part">{t('safety.offloaded')}</h2>
    <p class="muted wide">{t('safety.offloaded_help', { n: safety.total.offloaded })}</p>
    {#if chosen.length > 0}
      {@render list(chosen)}
    {/if}
  {/if}
  {#if safety.next}
    <p class="actions after">
      <button onclick={more} disabled={busy} aria-busy={busy}>{t('safety.more')}</button>
    </p>
  {/if}

  {#if used.length > 0}
    <h2 class="part">{t('safety.projects')}</h2>
    <p class="muted wide">{t('safety.projects_help')}</p>
    <p class="legend muted">
      {#each LEVELS as level (level)}
        <span><i class="c{level}"></i>{t(`safety.copies.${level}`)}</span>
      {/each}
    </p>
    <div class="scroll">
      <table>
        <thead>
          <tr>
            <th>{t('projects.column.name')}</th>
            <th class="n">{t('media.files')}</th>
            <th>{t('safety.copies')}</th>
            <th>{t('safety.at_risk')}</th>
          </tr>
        </thead>
        <tbody>
          {#each every ? used : used.slice(0, SHOWN) as project (project.id)}
            <tr>
              <td><strong>{project.name}</strong></td>
              <td class="n">{project.files}</td>
              <td>
                <span
                  class="bar"
                  role="img"
                  aria-label={LEVELS.map((level) => copies(project, level)).join(', ')}
                >
                  {#each LEVELS as level (level)}
                    {#if project.copies[level] > 0}
                      <span
                        class="c{level}"
                        style:flex-grow={project.copies[level]}
                        title={copies(project, level)}
                      ></span>
                    {/if}
                  {/each}
                </span>
              </td>
              <td>
                {#each risks(project) as line (line)}
                  <div class="warn">{line}</div>
                {:else}
                  <span class="muted">{t('safety.project_ok')}</span>
                {/each}
                {#if project.offloaded > 0}
                  <br /><small>{t('safety.project_offloaded', { n: project.offloaded })}</small>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    {#if !every && used.length > SHOWN}
      <p class="actions after">
        <button class="link" onclick={() => (every = true)}>
          {t('safety.all_projects', { n: used.length })}
        </button>
      </p>
    {/if}
  {/if}
{/if}

<style>
  @media (max-width: 640px) {
    .file {
      grid-column: 1 / -1;
    }
  }
  .after {
    margin-top: 14px;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 16px;
    margin: 10px 0;
    font-size: 13px;
  }
  .legend i {
    display: inline-block;
    width: 12px;
    height: 8px;
    margin-right: 6px;
    border-radius: 2px;
  }
  .bar {
    display: flex;
    gap: 2px;
    min-width: 140px;
    height: 8px;
  }
  .bar span {
    min-width: 4px;
    border-radius: 2px;
  }
  .c0 {
    background: var(--bad);
  }
  .c1 {
    background: var(--warn);
  }
  .c2 {
    background: var(--clip-b);
  }
  .c3 {
    background: var(--clip-a);
  }
</style>
