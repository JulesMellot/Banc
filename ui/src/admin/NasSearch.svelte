<!-- Looks for files, below a folder or on the whole NAS. -->
<script lang="ts">
  import { untrack } from 'svelte';

  import { t } from '../lib/i18n';
  import { hrefOf, type NasRoute } from '../lib/routes';

  let { route, label }: { route: NasRoute; label: string } = $props();

  let search = $state(untrack(() => route.search ?? ''));

  function find(event: SubmitEvent) {
    event.preventDefault();
    const next: NasRoute = { ...route, search: search.trim() };
    delete next.absent;
    delete next.versions;
    if (search.trim() === '') {
      delete next.search;
    }
    window.location.hash = hrefOf(next);
  }
</script>

<form role="search" onsubmit={find}>
  <label>
    <span class="sr">{label}</span>
    <input
      type="search"
      bind:value={search}
      maxlength="120"
      autocomplete="off"
      placeholder={label}
    />
  </label>
  <button type="submit">{t('history.find')}</button>
</form>

<style>
  form {
    display: flex;
    gap: 8px;
    max-width: 460px;
  }
  label {
    flex: 1;
  }
</style>
