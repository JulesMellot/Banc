<!-- A text shown once, to copy. -->
<script lang="ts">
  import { t, type MessageKey } from '../lib/i18n';

  let { value, copy }: { value: string; copy: MessageKey } = $props();
  let copied = $state(false);

  async function take() {
    try {
      await navigator.clipboard.writeText(value);
      copied = true;
    } catch {
      // The browser said no: the text is on the screen, to select.
      copied = false;
    }
  }
</script>

<code translate="no">{value}</code>
<button class="primary" onclick={take}>{t(copied ? 'common.copied' : copy)}</button>

<style>
  code {
    width: 100%;
    padding: 9px 11px;
    background: var(--side);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    user-select: all;
  }
</style>
