<!-- The day and the camera of a card, those that have to be said. -->
<script lang="ts">
  import { t } from '../lib/i18n';

  let {
    day = $bindable(),
    camera = $bindable(),
    asksDay = true,
    asksCamera = true,
  }: { day: number; camera: string; asksDay?: boolean; asksCamera?: boolean } = $props();
</script>

<div>
  {#if asksDay}
    <label>
      {t('ingest.day')}
      <input type="number" bind:value={day} min="1" max="999" required />
    </label>
  {/if}
  {#if asksCamera}
    <label>
      {t('ingest.camera')}
      <input
        bind:value={camera}
        maxlength="8"
        pattern="[A-Za-z0-9]+"
        required
        autocomplete="off"
        placeholder={t('ingest.camera_hint')}
      />
    </label>
  {/if}
</div>

<style>
  div {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 14px;
  }
</style>
