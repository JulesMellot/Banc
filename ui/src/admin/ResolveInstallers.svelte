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

  let {
    files,
    installers,
    allowDowngrade,
    onInstallers,
    onDowngrade,
  }: {
    files: StoredFile[];
    installers: PackageBuild[];
    allowDowngrade: boolean;
    onInstallers: (installers: PackageBuild[]) => void;
    onDowngrade: (allow: boolean) => void;
  } = $props();

  const set = (os: Os, build: PackageBuild | null) =>
    onInstallers(withInstaller(installers, os, build));

  function choose(os: Os, blake3: string) {
    const stored = files.find((file) => file.blake3 === blake3);
    set(os, stored ? resolveBuild(os, stored) : null);
  }
</script>

<div class="installers">
  <h3>{t('packages.resolve_installers')}</h3>
  <small>{t('packages.resolve_installers_hint')}</small>
  {#each SYSTEMS as os (os)}
    {@const build = installerOf(installers, os)}
    <div class="installer">
      <label>
        {t(`os.${os}`)}
        <select
          value={build?.file?.blake3 ?? ''}
          onchange={(event) => choose(os, event.currentTarget.value)}
        >
          <option value="">{t('packages.resolve_by_hand')}</option>
          {#each files.filter((file) => mayInstallResolve(os, file.name)) as file (file.blake3)}
            <option value={file.blake3}>{file.name}</option>
          {/each}
        </select>
      </label>
      {#if build && takesArgs(build.kind)}
        <label>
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
  {#if installers.length > 0}
    <small>{t('packages.resolve_args_hint')}</small>
    <label class="inline">
      <input
        type="checkbox"
        checked={allowDowngrade}
        onchange={(event) => onDowngrade(event.currentTarget.checked)}
      />
      {t('packages.allow_downgrade')}
    </label>
    <small>{t('packages.allow_downgrade_hint')}</small>
  {/if}
</div>

<style>
  .installers {
    flex-basis: 100%;
    display: grid;
    gap: 0.6rem;
  }
  h3 {
    margin: 0;
    color: var(--text-2);
    font-size: 0.8rem;
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .installer {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(14rem, 1fr));
    gap: 0.75rem;
  }
  .inline {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-weight: 450;
  }
</style>
