<!-- The settings that new projects start with. -->
<script lang="ts">
  import { decimal } from '../lib/i18n/current.svelte';

  import {
    acesOutputs,
    api,
    cameraSpaces,
    colorManagements,
    frameRates,
    proxyFormats,
    scalings,
    screenSpaces,
    toneMappings,
    workingSpaces,
    type ProjectTemplate,
  } from '../lib/api';
  import { t } from '../lib/i18n';
  import {
    colorFields,
    draftOf,
    emptyDraft,
    proxyHelp,
    sizeNames,
    sizeOf,
    sizes,
    toSave,
    type Size,
  } from '../lib/template';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  let draft = $state(emptyDraft());
  /** Someone wants to type the size. */
  let typed = $state(false);
  let saving = $state(false);
  let form = $state<HTMLFormElement>();
  /** The server replaces the template that has the same name. */
  const size = $derived(typed ? undefined : sizeOf(draft));
  const colors = $derived(colorFields(draft.color));
  const known = $derived(team.templates.some((one) => one.name === draft.name.trim()));

  async function save(event: SubmitEvent) {
    event.preventDefault();
    saving = true;
    if (await team.change(() => api.saveTemplate(toSave(draft)))) {
      draft = emptyDraft();
      typed = false;
    }
    saving = false;
  }

  function choose(name: string) {
    typed = name === '';
    if (!typed) [draft.width, draft.height] = sizes[name as Size];
  }

  function edit(template: ProjectTemplate) {
    draft = draftOf(template);
    typed = false;
    form?.querySelector('input')?.focus();
  }

  async function remove({ id, name }: ProjectTemplate) {
    if (
      await team.asking.ask(
        t('templates.delete_title', { name }),
        t('templates.delete_confirm'),
        'templates.delete',
        true,
      )
    ) {
      await team.change(() => api.deleteTemplate(id));
    }
  }
</script>

<Head
  title={t('templates.title')}
  intro={t('templates.help')}
  back={{ page: 'projects', text: t('nav.projects') }}
/>

{#if team.templates.length === 0}
  <p class="muted wide">{t('templates.empty')}</p>
{:else}
  <table class="lines">
    <tbody>
      {#each team.templates as template (template.id)}
        <tr>
          <td>
            <strong>{template.name}</strong><br />
            <small>
              {t('templates.summary', {
                width: template.width,
                height: template.height,
                rate: decimal(template.frame_rate),
                color: t(`templates.color.${template.color}`),
                proxy: t(`templates.proxy.${template.proxy}`),
              })}
            </small>
          </td>
          <td class="n">
            <span class="actions">
              <button class="link" onclick={() => edit(template)}>{t('templates.edit')}</button>
              <button class="link danger" onclick={() => remove(template)}>
                {t('templates.delete')}
              </button>
            </span>
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

<h2 class="part">{t(known ? 'templates.change' : 'templates.new')}</h2>
<form class="page" onsubmit={save} bind:this={form}>
  <div class="fields">
    <label class="whole">
      {t('templates.name')}
      <input bind:value={draft.name} required maxlength="64" autocomplete="off" />
    </label>
    <label>
      {t('templates.size')}
      <select value={size ?? ''} onchange={(event) => choose(event.currentTarget.value)}>
        {#each sizeNames as name (name)}
          <option value={name}>
            {t(`templates.size.${name}`)} ({sizes[name][0]} × {sizes[name][1]})
          </option>
        {/each}
        <option value="">{t('templates.size.other')}</option>
      </select>
    </label>
    {#if !size}
      <label>
        {t('templates.width')}
        <input type="number" bind:value={draft.width} required min="240" max="16384" step="2" />
      </label>
      <label>
        {t('templates.height')}
        <input type="number" bind:value={draft.height} required min="240" max="16384" step="2" />
      </label>
    {/if}
    <label>
      {t('templates.frame_rate')}
      <select bind:value={draft.frame_rate}>
        {#each frameRates as rate (rate)}
          <option value={rate}>{decimal(rate)}</option>
        {/each}
      </select>
    </label>
    <label>
      {t('templates.scaling')}
      <select bind:value={draft.scaling}>
        <option value={undefined}>{t('templates.as_resolve')}</option>
        {#each scalings as scaling (scaling)}
          <option value={scaling}>{t(`templates.scaling.${scaling}`)}</option>
        {/each}
      </select>
    </label>
    <label class="whole">
      {t('templates.proxy')}
      <select bind:value={draft.proxy}>
        {#each proxyFormats as proxy (proxy)}
          <option value={proxy}>{t(`templates.proxy.${proxy}`)}</option>
        {/each}
      </select>
      <small class="muted">{t(`templates.proxy_help.${proxyHelp(draft.proxy)}`)}</small>
    </label>
  </div>
  <div class="fields">
    <label class="whole">
      {t('templates.color')}
      <select bind:value={draft.color}>
        {#each colorManagements as color (color)}
          <option value={color}>{t(`templates.color.${color}`)}</option>
        {/each}
      </select>
      <small class="muted">{t(`templates.color_help.${draft.color}`)}</small>
    </label>
    {#if colors.includes('input')}
      <label>
        {t('templates.input')}
        <select bind:value={draft.details.input}>
          <option value={undefined}>{t('templates.as_resolve')}</option>
          <optgroup label={t('templates.cameras')}>
            {#each cameraSpaces as space (space)}
              <option value={space}>{t(`templates.space.${space}`)}</option>
            {/each}
          </optgroup>
          <optgroup label={t('templates.screens')}>
            {#each screenSpaces as space (space)}
              <option value={space}>{t(`templates.space.${space}`)}</option>
            {/each}
          </optgroup>
        </select>
      </label>
    {/if}
    {#if colors.includes('timeline')}
      <label>
        {t('templates.timeline')}
        <select bind:value={draft.details.timeline}>
          <option value={undefined}>{t('templates.as_resolve')}</option>
          {#each workingSpaces as space (space)}
            <option value={space}>{t(`templates.space.${space}`)}</option>
          {/each}
        </select>
      </label>
    {/if}
    {#if colors.includes('output')}
      <label>
        {t('templates.output')}
        <select bind:value={draft.details.output}>
          <option value={undefined}>{t('templates.as_resolve')}</option>
          {#each screenSpaces as space (space)}
            <option value={space}>{t(`templates.space.${space}`)}</option>
          {/each}
        </select>
      </label>
    {/if}
    {#if colors.includes('tone_mapping')}
      <label>
        {t('templates.tone_mapping')}
        <select bind:value={draft.details.tone_mapping}>
          <option value={undefined}>{t('templates.as_resolve')}</option>
          {#each toneMappings as mapping (mapping)}
            <option value={mapping}>{t(`templates.tone_mapping.${mapping}`)}</option>
          {/each}
        </select>
      </label>
    {/if}
    {#if colors.includes('aces_output')}
      <label>
        {t('templates.output')}
        <select bind:value={draft.details.aces_output}>
          <option value={undefined}>{t('templates.as_resolve')}</option>
          {#each acesOutputs as output (output)}
            <option value={output}>{t(`templates.aces.${output}`)}</option>
          {/each}
        </select>
      </label>
    {/if}
  </div>
  <div class="actions">
    <button
      type="submit"
      class="primary"
      disabled={saving || draft.name.trim() === ''}
      aria-busy={saving}
    >
      {t(saving ? 'common.saving' : 'templates.save')}
    </button>
  </div>
</form>

<style>
  td .actions {
    justify-content: flex-end;
  }
</style>
