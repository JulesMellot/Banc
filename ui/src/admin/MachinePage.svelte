<!-- One machine: what it is, how it stands, and how to cut it off. -->
<script lang="ts">
  import Row from '../app/Row.svelte';
  import { api, PERSON_ROLES, type PersonRole } from '../lib/api';
  import { systemText } from '../lib/format';
  import { presenceOf } from '../lib/home';
  import { t } from '../lib/i18n';
  import { wayText, whyKey } from '../lib/link';
  import { foundKey, stateKey } from '../lib/manifest';
  import { usesResolve } from '../lib/software';
  import { revokeQuestion } from '../lib/revoke';
  import { hrefOf } from '../lib/routes';
  import { whenText } from '../lib/when';
  import Disk from './Disk.svelte';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';
  import { toneOf } from './tone';

  let { team, id }: { team: Team; id: number } = $props();

  let busy = $state(false);

  const machine = $derived(team.machines.find((one) => one.id === id));
  const report = $derived(team.grid.find((one) => one.machine_id === id)?.report);
  const safety = $derived(team.safety?.machines.find((one) => one.id === id));
  const published = $derived(team.manifest?.published?.version ?? null);
  const behind = $derived(
    published !== null && report !== undefined && (report.manifest_version ?? 0) < published,
  );
  const packages = $derived(report?.packages ?? []);

  // Nothing of Resolve is asked of a camera assistant.
  const wantsResolve = $derived(machine !== undefined && usesResolve(machine));

  async function changePerson(select: HTMLSelectElement) {
    busy = true;
    await team.change(() => api.changePerson(id, select.value as PersonRole));
    // As it was, if the server said no.
    select.value = machine?.person_role ?? '';
    busy = false;
  }

  async function revoke() {
    if (!machine) {
      return;
    }
    const { name } = machine;
    if (
      await team.asking.ask(
        t('machines.revoke_action'),
        t(revokeQuestion(machine), { name }),
        'machines.revoke',
        true,
      )
    ) {
      busy = true;
      await team.change(() => api.revokeMachine(id));
      busy = false;
    }
  }
</script>

{#if !machine}
  <Head title={t('common.gone')} back={{ page: 'team', text: t('nav.team') }} />
  <p>{t('machines.unknown')}</p>
{:else}
  {const presence = $derived(presenceOf(machine, team.now))}
  {const live = $derived(machine.revoked_at === null)}
  <Head
    title={machine.name}
    intro={live
      ? t(presence.text.key, presence.text.values)
      : t('machines.revoked_when', { when: whenText(machine.revoked_at, team.now) })}
    back={live ? { page: 'team', text: t('nav.team') } : { page: 'past', text: t('people.past') }}
  />

  {#if live && report?.refused}<p role="alert" class="wide">{t('machine.refused_help')}</p>{/if}

  <Row title={t('people.person')}>
    {machine.user_name}
    <small>
      {t(`machine_role.${machine.role}`)}{#if !live && machine.role === 'workstation'},
        {t(`person_role.${machine.person_role}`)}
      {/if}
    </small>
    {#if live && machine.role === 'workstation'}
      <small>{t(`invites.role.${machine.person_role}`)}</small>
    {/if}
    {#snippet action()}
      {#if live && machine.role === 'workstation'}
        <select
          aria-label={t('machines.person_role', { name: machine.user_name })}
          value={machine.person_role}
          disabled={busy}
          onchange={(event) => changePerson(event.currentTarget)}
        >
          {#each PERSON_ROLES as one (one)}
            <option value={one}>{t(`person_role.${one}`)}</option>
          {/each}
        </select>
      {/if}
    {/snippet}
  </Row>
  {#if live}
    <Row title={t('machines.disk')}>
      {#if safety?.storage}
        <Disk state={safety} />
        {#if safety.low}<small>{t('space.low')}</small>{/if}
      {:else}
        <span class="muted">{t('space.unknown')}</span>
      {/if}
    </Row>
    <Row title={t('machines.only_here')}>
      {#if safety}
        {#if safety.alone > 0 || safety.offloaded === 0}
          <span class={safety.alone > 0 ? 'warn' : ''}>
            {t(safety.alone > 0 ? 'space.alone' : 'space.none_alone', { n: safety.alone })}
          </span>
        {/if}
        {#if safety.offloaded > 0}
          <span class="muted">{t('space.offloaded', { n: safety.offloaded })}</span>
        {/if}
      {:else}
        <span class="muted">
          {t(team.safety === undefined ? 'copies.counting' : 'copies.unknown')}
        </span>
      {/if}
      {#snippet action()}
        {#if safety && safety.alone + safety.offloaded > 0}
          <a href={hrefOf({ page: 'files' })}>{t('projects.see_files')}</a>
        {/if}
      {/snippet}
    </Row>
  {/if}
  {#if wantsResolve || machine.resolve}
    <Row title={t('machines.resolve')}>
      {#if machine.resolve}
        <span>
          {machine.resolve.version}
          {#if machine.resolve.edition}{t(`machines.edition.${machine.resolve.edition}`)}{/if}
        </span>
      {:else}
        <span class="muted">{t('machines.resolve_missing')}</span>
      {/if}
      {#if live && report?.resolve_mismatch}
        <span class="bad">
          {t('machine.resolve_mismatch', { version: report.resolve_required ?? '' })}
        </span>
      {/if}
      {#if live && machine.older_resolve}
        <span class="warn">
          {t('machine.older_resolve', {
            version: machine.older_resolve.version,
            other: machine.older_resolve.newer_machine,
            newer: machine.older_resolve.newer_version,
          })}
        </span>
      {/if}
      {#if live && report?.resolve_installer}
        <small>{t(`grid.resolve.${report.resolve_installer.phase}`)}</small>
      {/if}
    </Row>
  {/if}
  {#if live && machine.way}
    {const why = $derived(whyKey(machine.way, 'server'))}
    <Row title={t('machines.link')}>
      {wayText(machine.way)}
      {#if why}<small>{t(why)}</small>{/if}
    </Row>
  {/if}
  <Row title={t('machines.system')}>
    {systemText(t(`os.${machine.os}`), machine.os_version)}
    <small>{machine.arch}</small>
  </Row>
  <Row title={t('machines.banc')}>
    {machine.agent_version}
    <small>{t('machines.joined', { when: whenText(machine.enrolled_at, team.now) })}</small>
  </Row>

  {#if live && machine.role !== 'depot'}
    <h2 class="part">{t('nav.software')}</h2>
    {#if !report}
      <p class="muted">{t('machines.no_report')}</p>
    {:else}
      {#if behind}<p class="warn wide">{t('machine.behind_help')}</p>{/if}
      {#if packages.length === 0}
        <p class="muted">{t('machines.no_software')}</p>
      {:else}
        <table class="lines">
          <tbody>
            {#each packages as item (item.id)}
              {const found = $derived(foundKey(item.found))}
              <tr>
                <td>
                  <a href={hrefOf({ page: 'package', id: item.id })} translate="no">{item.id}</a>
                  <span class="muted">{item.version ?? ''}</span>
                </td>
                <td class="n">
                  <span class={toneOf(item.state)}>{t(stateKey(item.state, item.found))}</span>
                  {#if found}<br /><small>{t(found)}</small>{/if}
                  {#if item.error}<br /><small class="error"><code>{item.error}</code></small>{/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    {/if}
  {/if}

  {#if live}
    <div class="quiet">
      <button class="link danger" onclick={revoke} disabled={busy} aria-busy={busy}>
        {t('machines.revoke_action')}
      </button>
      <small>
        {t(machine.role === 'depot' ? 'machines.revoke_help_nas' : 'machines.revoke_help')}
      </small>
    </div>
  {/if}
{/if}

<style>
  .error {
    white-space: normal;
  }
</style>
