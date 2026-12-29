<!-- What identifies this workstation, for whoever helps from afar. -->
<script lang="ts">
  import { personOf, type AgentStatus } from '../lib/agent';
  import { t } from '../lib/i18n';
  import { wayText, whyKey } from '../lib/link';

  let { status }: { status: AgentStatus } = $props();

  const enrollment = $derived(status.enrollment);
  const server = $derived(status.ways?.server);
  const why = $derived(server ? whyKey(server, 'machine') : null);
</script>

{#if enrollment}
  <dl>
    <dt>{t('workstation.name')}</dt>
    <dd>{enrollment.name}</dd>
    <dt>{t('workstation.connection')}</dt>
    <dd class={{ connected: 'ok', connecting: 'warn', revoked: 'bad' }[enrollment.connection]}>
      {t(`connection.${enrollment.connection}`)}
    </dd>
    {#if server}
      <dt>{t('workstation.link')}</dt>
      <dd>
        {wayText(server)}
        {#if why}<br /><small>{t(why)}</small>{/if}
      </dd>
    {/if}
    {#each status.ways?.peers ?? [] as peer (`${peer.purpose} ${peer.key}`)}
      <dt>
        {t(`link.peer.${peer.purpose}`, { name: peer.name ?? t('link.another') })}
      </dt>
      <dd>{wayText(peer)}</dd>
    {/each}
    <dt>{t('workstation.server')}</dt>
    <dd>{enrollment.server}</dd>
    <dt>{t('workstation.role')}</dt>
    <dd>
      {t(`person_role.${personOf(enrollment)}`)}, {t(`machine_role.${enrollment.machine_role}`)}
    </dd>
    <dt>{t('workstation.system')}</dt>
    <dd>{status.inventory.os_version}</dd>
    <dt>{t('workstation.admin_key')}</dt>
    <dd><code>{enrollment.admin_fingerprint}</code></dd>
    <dt>{t('workstation.version')}</dt>
    <dd>{status.version}</dd>
  </dl>
{/if}

<style>
  dl {
    display: grid;
    grid-template-columns: minmax(90px, max-content) minmax(0, 1fr);
    gap: 5px 16px;
    margin: 0;
  }
  dt {
    max-width: 180px;
    color: var(--muted);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
</style>
