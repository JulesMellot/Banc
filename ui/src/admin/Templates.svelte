<!-- The settings that new projects start with. -->
<script lang="ts">
  import {
    api,
    colorManagements,
    frameRates,
    proxyFormats,
    type NewTemplate,
    type ProjectTemplate,
  } from '../lib/api';
  import { t } from '../lib/i18n';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  const EMPTY: NewTemplate = {
    name: '',
    width: 1920,
    height: 1080,
    frame_rate: '25',
    color: 'davinci_yrgb',
    proxy: 'dnxhr_lb',
  };

  let draft = $state<NewTemplate>({ ...EMPTY });
  let saving = $state(false);
  let form = $state<HTMLFormElement>();
  /** The server replaces the template that has the same name. */
  const known = $derived(team.templates.some((one) => one.name === draft.name.trim()));

  async function save(event: SubmitEvent) {
    event.preventDefault();
    saving = true;
    if (await team.change(() => api.saveTemplate({ ...draft, name: draft.name.trim() }))) {
      draft = { ...EMPTY };
    }
    saving = false;
  }

  function edit({ name, width, height, frame_rate, color, proxy }: ProjectTemplate) {
    draft = { name, width, height, frame_rate, color, proxy };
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
                rate: template.frame_rate.replace('.', ','),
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
      {t('templates.width')}
      <input type="number" bind:value={draft.width} required min="240" max="16384" step="2" />
    </label>
    <label>
      {t('templates.height')}
      <input type="number" bind:value={draft.height} required min="240" max="16384" step="2" />
    </label>
    <label>
      {t('templates.frame_rate')}
      <select bind:value={draft.frame_rate}>
        {#each frameRates as rate (rate)}
          <option value={rate}>{rate.replace('.', ',')}</option>
        {/each}
      </select>
    </label>
    <label>
      {t('templates.color')}
      <select bind:value={draft.color}>
        {#each colorManagements as color (color)}
          <option value={color}>{t(`templates.color.${color}`)}</option>
        {/each}
      </select>
    </label>
    <label>
      {t('templates.proxy')}
      <select bind:value={draft.proxy}>
        {#each proxyFormats as proxy (proxy)}
          <option value={proxy}>{t(`templates.proxy.${proxy}`)}</option>
        {/each}
      </select>
    </label>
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
