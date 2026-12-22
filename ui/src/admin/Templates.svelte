<script lang="ts">
  import {
    colorManagements,
    frameRates,
    proxyFormats,
    type NewTemplate,
    type ProjectTemplate,
  } from '../lib/api';
  import { t } from '../lib/i18n';

  let {
    templates,
    onSave,
    onDelete,
  }: {
    templates: ProjectTemplate[];
    onSave: (template: NewTemplate) => Promise<boolean>;
    onDelete: (template: ProjectTemplate) => void;
  } = $props();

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

  async function save(event: SubmitEvent) {
    event.preventDefault();
    saving = true;
    if (await onSave({ ...draft, name: draft.name.trim() })) {
      draft = { ...EMPTY };
    }
    saving = false;
  }

  function edit({ name, width, height, frame_rate, color, proxy }: ProjectTemplate) {
    draft = { name, width, height, frame_rate, color, proxy };
  }
</script>

<section>
  <h2>{t('templates.title')}</h2>
  <p>{t('templates.help')}</p>
  {#if templates.length === 0}
    <p class="empty">{t('templates.empty')}</p>
  {:else}
    <ul>
      {#each templates as template (template.id)}
        <li>
          <strong>{template.name}</strong>
          <small>
            {t('templates.summary', {
              width: template.width,
              height: template.height,
              rate: template.frame_rate.replace('.', ','),
              color: t(`templates.color.${template.color}`),
              proxy: t(`templates.proxy.${template.proxy}`),
            })}
          </small>
          <button class="ghost small" onclick={() => edit(template)}>{t('templates.edit')}</button>
          <button class="ghost small" onclick={() => onDelete(template)}>
            {t('templates.delete')}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
  <form onsubmit={save}>
    <label>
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
    <button type="submit" disabled={saving || draft.name.trim() === ''}>
      {t('templates.save')}
    </button>
  </form>
</section>

<style>
  ul {
    list-style: none;
    padding: 0;
  }
  li {
    padding: 0.4rem 0;
  }
  form {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
    gap: 0.75rem;
    align-items: end;
  }
</style>
