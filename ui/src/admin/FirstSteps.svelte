<!-- The first visits: the key, the NAS, the people. One thing at a time. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { isInvited, type Step } from '../lib/home';
  import { t } from '../lib/i18n';
  import { hrefOf } from '../lib/routes';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team, steps }: { team: Team; steps: Step[] } = $props();

  /** What the person does in the application shows here by itself. */
  const LOOK_EVERY_MS = 10_000;

  onMount(() => {
    const timer = setInterval(() => {
      if (document.visibilityState === 'visible' && !team.busy) {
        void team.follow();
      }
    }, LOOK_EVERY_MS);
    return () => clearInterval(timer);
  });
</script>

<Head title={t('first.title')} intro={t('first.intro')} />
<ol class="plain">
  {#each steps as step, index (step.name)}
    {@const invited = step.state !== 'done' && isInvited(step.name, team.invites)}
    <li class={step.state} aria-current={step.state === 'now' ? 'step' : undefined}>
      <span class="number" aria-hidden="true">{index + 1}</span>
      <div class="stack">
        <h2>{t(`first.${step.name}`)}</h2>
        {#if step.state === 'done'}
          <p class="ok">{t(`first.${step.name}_done`)}</p>
        {:else}
          <p class="muted">{t(`first.${step.name}_help`)}</p>
          {#if invited}<p>{t(`first.${step.name === 'nas' ? 'nas' : 'person'}_invited`)}</p>{/if}
          {#if step.state === 'now' && step.name === 'key'}
            <ol class="how">
              <li>{t('first.key_install')}</li>
              <li>{t('first.key_create')}</li>
              <li>{t('first.key_register')}</li>
            </ol>
          {:else if step.name !== 'key' && team.hasKey}
            <a
              class="button"
              class:primary={step.state === 'now' && !invited}
              href={hrefOf({ page: step.name === 'nas' ? 'invite_nas' : 'invite' })}
            >
              {t(step.name === 'nas' ? 'home.invite_nas' : 'people.invite')}
            </a>
          {/if}
        {/if}
      </div>
    </li>
  {/each}
</ol>

<style>
  .plain {
    max-width: 640px;
  }
  .plain > li {
    display: grid;
    grid-template-columns: 34px minmax(0, 1fr);
    padding: 16px 0;
    border-top: 1px solid var(--line);
  }
  .number {
    font-size: 17px;
    font-weight: 650;
    line-height: 1.3;
  }
  .later h2,
  .later .number {
    color: var(--muted);
  }
  .how {
    display: grid;
    gap: 6px;
    margin: 0;
    padding-left: 20px;
    max-width: 65ch;
  }
</style>
