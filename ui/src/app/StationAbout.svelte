<!-- What identifies this workstation, for whoever helps from afar. -->
<script lang="ts">
  import type { AgentStatus } from '../lib/agent';
  import { t } from '../lib/i18n';

  let { status }: { status: AgentStatus } = $props();

  const enrollment = $derived(status.enrollment);
</script>

{#if enrollment}
  <dl>
    <dt>{t('workstation.name')}</dt>
    <dd>{enrollment.name}</dd>
    <dt>{t('workstation.connection')}</dt>
    <dd class={{ connected: 'ok', connecting: 'warn', revoked: 'bad' }[enrollment.connection]}>
      {t(`connection.${enrollment.connection}`)}
    </dd>
    <dt>{t('workstation.server')}</dt>
    <dd>{enrollment.server}</dd>
    <dt>{t('workstation.role')}</dt>
    <dd>
      {t(`person_role.${enrollment.person_role}`)}, {t(`machine_role.${enrollment.machine_role}`)}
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
