<!-- What Banc could not find out about a file. -->
<script lang="ts">
  import { CONTENTS } from '../lib/guess';
  import { t } from '../lib/i18n';
  import { fileSize, SYSTEMS } from '../lib/manifest';
  import type { Team } from './team.svelte';
  import type { Candidate, Uploads } from './uploads.svelte';

  let { team, uploads, candidate }: { team: Team; uploads: Uploads; candidate: Candidate } =
    $props();

  const group = $props.id();
  let busy = $state(false);

  const { stored, found } = $derived(candidate);
  const packages = $derived(team.manifest?.draft.packages ?? []);
  const known = $derived(packages.find((item) => item.id === found.id));
  const answers = $derived(candidate.answers);
  const ready = $derived(
    answers.version.trim() !== '' &&
      (candidate.into !== null || answers.id.trim() !== '') &&
      (found.installer !== null || (answers.content !== null && answers.systems.length > 0)),
  );

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    await uploads.answer(candidate);
    busy = false;
  }

  function toggle(os: (typeof SYSTEMS)[number], on: boolean) {
    answers.systems = on
      ? [...answers.systems, os]
      : answers.systems.filter((other) => other !== os);
  }
</script>

<form class="page candidate" onsubmit={submit}>
  <div>
    <h2>{t('candidate.title', { name: stored.name })}</h2>
    <p class="muted">{fileSize(stored.size)}. {t('candidate.help')}</p>
  </div>
  {#if found.packed}<p class="warn">{t('candidate.packed')}</p>{/if}

  {#if known}
    <fieldset>
      <legend>{t('candidate.which')}</legend>
      <label class="check">
        <input
          type="radio"
          name="{group}-into"
          checked={candidate.into !== null}
          onchange={() => (candidate.into = known.id)}
        />
        {t('candidate.into', { name: known.id, version: known.version })}
      </label>
      <label class="check">
        <input
          type="radio"
          name="{group}-into"
          checked={candidate.into === null}
          onchange={() => (candidate.into = null)}
        />
        {t('candidate.other')}
      </label>
    </fieldset>
  {/if}

  <div class="fields">
    {#if candidate.into === null}
      <label>
        {t('packages.name')}
        <input
          bind:value={answers.id}
          required
          maxlength="64"
          autocomplete="off"
          spellcheck="false"
        />
      </label>
    {/if}
    <label>
      {t('packages.version')}
      <input
        bind:value={answers.version}
        required
        maxlength="64"
        autocomplete="off"
        placeholder={t('candidate.version_example')}
      />
    </label>
    {#if !found.installer}
      <label>
        {t('candidate.content')}
        <select bind:value={answers.content} required>
          <option value={null}>{t('candidate.choose')}</option>
          {#each CONTENTS as content (content)}
            <option value={content}>{t(`content.${content}`)}</option>
          {/each}
        </select>
      </label>
    {/if}
  </div>
  {#if !found.installer}
    <fieldset>
      <legend>{t('candidate.systems')}</legend>
      <div class="actions">
        {#each SYSTEMS as os (os)}
          <label class="check">
            <input
              type="checkbox"
              checked={answers.systems.includes(os)}
              onchange={(event) => toggle(os, event.currentTarget.checked)}
            />
            {t(`os.${os}`)}
          </label>
        {/each}
      </div>
    </fieldset>
  {/if}
  <div class="actions">
    <button type="submit" disabled={busy || !ready} aria-busy={busy}>
      {t(busy ? 'candidate.working' : 'candidate.add')}
    </button>
    <button type="button" class="link" onclick={() => uploads.drop(candidate)} disabled={busy}>
      {t('candidate.drop')}
    </button>
  </div>
</form>

<style>
  .candidate {
    margin-top: 18px;
    padding: 18px 0 22px;
    border-top: 1px solid var(--line);
  }
  h2 + p {
    margin-top: 4px;
  }
</style>
