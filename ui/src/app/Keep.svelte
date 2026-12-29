<!-- What this workstation keeps of a project: all of it, the proxies only, or
     nothing. Banc follows the choice, file by file proven at the NAS. -->
<script lang="ts">
  import { isOld, keptGroups, progressValues } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { t } from '../lib/i18n';
  import { change, followed, kept, KEEPS, sizeWith, type Keep } from '../lib/keep';
  import { fileSize } from '../lib/manifest';
  import type { Media } from '../lib/project';
  import type { Projects } from './projects.svelte';

  let {
    projects,
    project,
    media,
  }: {
    projects: Projects;
    project: Project;
    media: Media | null;
  } = $props();

  const id = $props.id();
  const archived = $derived(project.archived_at != null);
  const last = $derived(projects.states[project.name]);
  const now = $derived(kept(last));
  /** Asked, and not agreed to yet. */
  let asked = $state<Keep | null>(null);
  const plan = $derived(
    asked === null || media === null ? null : change(media, asked, projects.space),
  );
  /** Rushes copied or fetched here: they stay until someone says so. */
  const extra = $derived(
    media === null || now !== 'proxies' ? 0 : change(media, 'proxies', null).frees.bytes,
  );
  const here = $derived(media === null ? 0 : change(media, 'nothing', null).frees.bytes);
  const working = $derived(projects.isDoing('keep', project));
  const result = $derived(followed(last?.report ?? null));
  const old = $derived(
    !archived && now !== 'nothing' && here > 0 && isOld(projects.space, project.name, projects.now),
  );
  const locked = $derived(projects.busy || projects.volume === 'missing');

  function ask(keep: Keep) {
    asked = keep === now ? null : keep;
  }

  function agree() {
    const keep = asked;
    if (keep !== null) {
      asked = null;
      void projects.withDisk(project, () => void projects.keep(project, keep));
    }
  }
</script>

{#if media !== null && (archived ? here > 0 || working : true)}
  <section aria-labelledby={id}>
    {#if !archived && media.arrives === false}
      <div class="line">
        <h2 {id}>{t('keep.title')}</h2>
        <span class="muted">{t('keep.camera')}</span>
      </div>
    {:else if archived}
      <div class="line">
        <h2 {id}>{t('keep.title')}</h2>
        <span class="muted">{t('keep.archived', { size: fileSize(here) })}</span>
        {#if asked === null && !working}
          <button class="link" onclick={() => (asked = 'nothing')} disabled={locked}>
            {t('keep.offload')}
          </button>
        {/if}
      </div>
    {:else}
      <div class="line" role="radiogroup" aria-labelledby={id}>
        <h2 {id}>{t('keep.title')}</h2>
        {#each KEEPS as keep (keep)}
          {#if keep !== 'nothing' || now !== null}
            <label class="check">
              <input
                type="radio"
                name={id}
                value={keep}
                checked={(asked ?? now) === keep}
                onchange={() => ask(keep)}
                disabled={locked}
              />
              <span>
                {t(`keep.${keep}`)}
                {#if keep !== 'nothing'}
                  <span class="muted">{fileSize(sizeWith(media, keep))}</span>
                {/if}
              </span>
            </label>
          {/if}
        {/each}
      </div>
      {#if asked === null && !working}
        {#if old}<p class="muted">{t('keep.old')}</p>{/if}
        {#if extra > 0}
          <p class="muted">
            {t('keep.extra', { size: fileSize(extra) })}
            <button class="link" onclick={() => (asked = 'proxies')} disabled={locked}>
              {t('keep.extra_action')}
            </button>
          </p>
        {/if}
      {/if}
    {/if}

    <div aria-live="polite">
      {#if working}
        <p>
          {t(projects.progress?.frees ? 'keep.freeing' : 'keep.working')}
          {#if projects.progress}{t('projects.progress', progressValues(projects.progress))}{/if}
        </p>
      {:else if asked !== null && plan !== null}
        <div class="note">
          {#if !archived}<p>{t(`keep.about.${asked}`)}</p>{/if}
          {#if plan.fetches.bytes > 0}
            <p>{t('keep.fetches', { size: fileSize(plan.fetches.bytes) })}</p>
          {/if}
          {#if plan.fits === false && projects.space}
            <p class="warn">
              {t('keep.tight', { size: fileSize(projects.space.available) })}
            </p>
          {/if}
          {#if plan.frees.files > 0}
            <p>{t('keep.frees')}</p>
            <p class="warn">{t('keep.only_nas')}</p>
          {/if}
          <div class="actions">
            <button class={plan.frees.files > 0 ? 'danger' : ''} onclick={agree} disabled={locked}>
              {#if plan.frees.files > 0}
                {t('keep.agree.free', { size: fileSize(plan.frees.bytes) })}
              {:else if plan.fetches.bytes > 0}
                {t('keep.agree.fetch', { size: fileSize(plan.fetches.bytes) })}
              {:else}
                {t('keep.agree.choose', { choice: t(`keep.${asked}`) })}
              {/if}
            </button>
            <button class="link" onclick={() => (asked = null)}>{t('keep.cancel')}</button>
          </div>
        </div>
      {:else if result}
        {#if result.freed.files > 0}
          <p class="ok">
            {t('keep.done', { n: result.freed.files, size: fileSize(result.freed.bytes) })}
          </p>
          {#if result.alone > 0}
            <p class="warn">{t('keep.alone', { n: result.alone })}</p>
          {/if}
        {/if}
        {#if result.leftOut.files > 0}
          <p class="warn">
            {t('keep.left_out', {
              n: result.leftOut.files,
              size: fileSize(result.leftOut.bytes),
            })}
          </p>
        {/if}
        {#if result.stays.files > 0}
          <p>
            {t('keep.stays', { n: result.stays.files, size: fileSize(result.stays.bytes) })}
          </p>
          {#each keptGroups(result.named) as group (group.id)}
            <details>
              <summary>{t(group.key, group.values)}</summary>
              <ul class="names">
                {#each group.files as file (file.path)}
                  <li>{t('free.file', { path: file.path, size: fileSize(file.size) })}</li>
                {/each}
              </ul>
            </details>
          {/each}
          {#if result.waiting}<p class="muted">{t('keep.waits')}</p>{/if}
          {#if result.named.length < result.stays.files}
            <p class="muted">{t('keep.more', { n: result.stays.files - result.named.length })}</p>
          {/if}
        {/if}
      {/if}
    </div>
  </section>
{/if}

<style>
  section,
  section > div:last-child {
    display: grid;
    gap: 8px;
  }
  section {
    margin-top: 16px;
  }
  section > div:last-child:empty {
    display: none;
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 18px;
    align-items: center;
  }
  h2 {
    font-size: 14px;
    font-weight: 600;
    font-stretch: 100%;
    line-height: inherit;
  }
  summary {
    font-weight: 400;
  }
</style>
