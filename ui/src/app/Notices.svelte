<!-- What needs a person, on top of every screen: one line, the most serious. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import type { Notice } from '../lib/notices';

  let {
    notices,
    busy,
    onAct,
  }: { notices: Notice[]; busy: boolean; onAct: (notice: Notice) => void } = $props();

  let open = $state(false);
  const shown = $derived(open ? notices : notices.slice(0, 1));
</script>

{#if notices.length > 0}
  <div class="strip" aria-live="polite">
    <ul class="plain">
      {#each shown as notice (notice.id)}
        <li>
          <p class={notice.level}>{t(notice.text.key, notice.text.values)}</p>
          {#if notice.action}
            <button class="link" onclick={() => onAct(notice)} disabled={busy}>
              {t(notice.action.label)}
            </button>
          {/if}
        </li>
      {/each}
    </ul>
    {#if notices.length > 1}
      <button class="link more" onclick={() => (open = !open)} aria-expanded={open}>
        {open ? t('window.fewer_notices') : t('window.other_notices', { n: notices.length - 1 })}
      </button>
    {/if}
  </div>
{/if}

<style>
  .strip {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 20px;
    flex: none;
    max-height: 40vh;
    padding: 9px 26px;
    overflow-y: auto;
    background: var(--raised);
  }
  ul {
    display: grid;
    gap: 6px;
    min-width: 0;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 14px;
    min-height: 24px;
  }
  p {
    min-width: 0;
    max-width: 85ch;
  }
  .more {
    flex: none;
    font-weight: 400;
    color: var(--muted);
  }
</style>
