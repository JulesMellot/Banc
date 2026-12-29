<!-- The installers of a version of Resolve, one per system. -->
<script lang="ts">
  import type { Os, PackageBuild, StoredFile } from '../lib/api';
  import { t } from '../lib/i18n';
  import {
    installerOf,
    mayInstallResolve,
    parseArgs,
    resolveBuild,
    SYSTEMS,
    takesArgs,
    withInstaller,
  } from '../lib/manifest';
  import FileButton from './FileButton.svelte';
  import Sending from './Sending.svelte';
  import type { Uploads } from './uploads.svelte';

  let {
    files,
    uploads,
    installers,
    allowDowngrade,
    onInstallers,
    onDowngrade,
  }: {
    files: StoredFile[];
    uploads: Uploads;
    installers: PackageBuild[];
    allowDowngrade: boolean;
    onInstallers: (installers: PackageBuild[]) => void;
    onDowngrade: (allow: boolean) => void;
  } = $props();

  let refused = $state<Os | null>(null);

  const set = (os: Os, build: PackageBuild | null) =>
    onInstallers(withInstaller(installers, os, build));

  function choose(os: Os, blake3: string) {
    const stored = files.find((file) => file.blake3 === blake3);
    set(os, stored ? resolveBuild(os, stored) : null);
  }

  async function send(os: Os, file: File | undefined) {
    refused = file && !mayInstallResolve(os, file.name) ? os : null;
    if (file && refused === null) {
      const stored = await uploads.one(file);
      if (stored) {
        set(os, resolveBuild(os, stored));
      }
    }
  }
</script>

<div>
  <h2>{t('packages.resolve_installers')}</h2>
  <p class="muted wide">{t('packages.resolve_installers_hint')}</p>
</div>
{#each SYSTEMS as os (os)}
  {const build = $derived(installerOf(installers, os))}
  <div class="installer">
    <label>
      {t(`os.${os}`)}
      <select
        value={build?.file?.blake3 ?? ''}
        onchange={(event) => choose(os, event.currentTarget.value)}
      >
        <option value="">{t('packages.resolve_by_hand')}</option>
        {#if build?.file && !files.some((file) => file.blake3 === build.file?.blake3)}
          <option value={build.file.blake3}>{build.file.name}</option>
        {/if}
        {#each files.filter((file) => mayInstallResolve(os, file.name)) as file (file.blake3)}
          <option value={file.blake3}>{file.name}</option>
        {/each}
      </select>
    </label>
    <FileButton
      text={t('packages.send')}
      disabled={uploads.sending !== null}
      onFiles={([file]) => send(os, file)}
    />
    {#if refused === os}<p role="alert">{t('packages.resolve_not_this')}</p>{/if}
    {#if build && takesArgs(build.kind)}
      <label class="args">
        {t('packages.args')}
        <input
          value={build.args.join(' ')}
          autocomplete="off"
          spellcheck="false"
          onchange={(event) => set(os, { ...build, args: parseArgs(event.currentTarget.value) })}
        />
      </label>
    {/if}
  </div>
{/each}
<Sending {uploads} />
{#if installers.length > 0}
  <p class="muted wide">{t('packages.resolve_args_hint')}</p>
  <label class="check">
    <input
      type="checkbox"
      checked={allowDowngrade}
      onchange={(event) => onDowngrade(event.currentTarget.checked)}
    />
    <span>
      {t('packages.allow_downgrade')}<br />
      <small>{t('packages.allow_downgrade_hint')}</small>
    </span>
  </label>
{/if}

<style>
  .installer {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 10px;
  }
  label:not(.check) {
    flex: 1 1 240px;
  }
  .installer > :global(button) {
    min-height: 38px;
  }
  .installer > .args,
  .installer > p {
    flex-basis: 100%;
  }
  h2 + p {
    margin-top: 4px;
  }
</style>
