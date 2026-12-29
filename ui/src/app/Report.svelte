<!-- The report of a day of shooting: a sheet to print, or a table. Nothing to
     fill in, it says what the copies of the cards already say. -->
<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';

  import type { Commands, Message } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { fileName } from '../lib/find';
  import { errorMessage, nowSeconds } from '../lib/format';
  import { t } from '../lib/i18n';
  import { decimal } from '../lib/i18n/current.svelte';
  import { fileSize } from '../lib/manifest';
  import { asFileName, dayReport, lengthText, reportDays, reportTable } from '../lib/report';
  import { dateText, momentText } from '../lib/when';
  import { Clips } from './clips.svelte';
  import type { CardDesk } from './desk.svelte';

  let {
    banc,
    project,
    desk,
    machine,
  }: {
    banc: Commands;
    project: Project;
    desk: CardDesk;
    /** The name of this workstation in the team. */
    machine: string;
  } = $props();

  const clips = untrack(() => new Clips(banc, project.name));
  let picked = $state<number | null>(null);
  let working = $state(false);
  let saved = $state(false);
  let error = $state('');
  /** When what is shown was looked at. */
  let looked = $state(nowSeconds());

  const layout = $derived(project.layout ?? 'classic');
  const days = $derived(reportDays(desk.cards, clips.list ?? [], layout));
  const day = $derived(picked !== null && days.includes(picked) ? picked : (days[0] ?? null));
  const report = $derived(
    day === null ? null : dayReport(day, desk.cards, clips.list ?? [], layout),
  );
  const title = $derived(project.title ?? project.name);
  const name = $derived(t('report.file', { project: title, day: day ?? 1 }));
  const say = ({ key, values }: Message) => t(key, values);

  async function look() {
    await Promise.all([desk.look(), clips.look()]);
    looked = nowSeconds();
  }

  // The name that a PDF is offered. The window keeps its own.
  $effect(() => {
    const before = document.title;
    document.title = asFileName(name);
    return () => (document.title = before);
  });
  onMount(() => void look());
  // More of a card is copied: its clips are known one by one.
  const copied = $derived(desk.cards.map((card) => card.copied).join(' '));
  $effect(() => {
    void copied;
    untrack(() => {
      looked = nowSeconds();
      if (clips.list !== null) void clips.look();
    });
  });

  /** Looks first: what leaves the window is not checked again by anyone. */
  async function give(how: () => Promise<boolean>) {
    working = true;
    saved = false;
    error = '';
    try {
      await look();
      await tick();
      if (!desk.lost && clips.error === '') saved = await how();
    } catch (e) {
      error = errorMessage(e);
    }
    working = false;
  }
  const print = () => give(() => banc.printReport().then(() => false));
  const save = () =>
    give(() => banc.saveReport(`${asFileName(name)}.csv`, reportTable(report!, say, decimal('.'))));
</script>

<div class="top">
  <header class="head">
    <div>
      <h1>{t('report.title')}</h1>
      <p>{t(days.length === 0 && clips.list !== null ? 'report.none' : 'report.fills')}</p>
    </div>
    {#if report && !desk.lost}
      <div class="actions">
        <button onclick={save} disabled={working || clips.list === null}>
          {t('report.table')}
        </button>
        <button class="primary" onclick={print} disabled={working || clips.list === null}>
          {t('report.print')}
        </button>
      </div>
    {/if}
  </header>
  {#if days.length > 1}
    <div class="days" role="group" aria-label={t('report.day_group')}>
      {#each days as one (one)}
        <button aria-pressed={one === day} onclick={() => (picked = one)}>
          {t('today.day', { day: one })}
        </button>
      {/each}
    </div>
  {/if}
  {#if desk.lost}<p role="alert">{t('today.lost')}</p>{/if}
  {#if clips.error}
    <p role="alert">
      {clips.error}
      <button class="link" onclick={look}>{t('common.retry')}</button>
    </p>
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if saved}<p role="status">{t('report.saved')}</p>{/if}
</div>

{#if report && !desk.lost && clips.list !== null}
  <article data-theme="light">
    <h1>{t('today.day', { day: report.day })}</h1>
    <p>
      {report.at === null
        ? t('report.about_undated', { project: title })
        : t('report.about', { project: title, date: dateText(report.at), machine })}
    </p>
    <dl>
      <div>
        <dd>{report.cards.length}</dd>
        <dt>{t('report.cards', { n: report.cards.length })}</dt>
      </div>
      <div>
        <dd>{report.clips}</dd>
        <dt>{t('report.clips', { n: report.clips })}</dt>
      </div>
      {#if report.seconds > 0}
        <div>
          <dd>{lengthText(report, say)}</dd>
          <dt>{t('report.rushes')}</dt>
        </div>
      {/if}
      <div>
        <dd>{fileSize(report.bytes)}</dd>
        <dt>{t('report.total')}</dt>
      </div>
      {#if report.ours > 0}
        <div>
          <dd>{t('report.of', { n: report.atNas, all: report.ours })}</dd>
          <dt>
            {t(report.ours === report.cards.length ? 'report.at_nas' : 'report.at_nas_ours')}
          </dt>
        </div>
      {/if}
    </dl>
    <table>
      <thead>
        <tr>
          <th>{t('report.head.card')}</th>
          <th class="n">{t('report.head.clips')}</th>
          <th class="n">{t('report.head.length')}</th>
          <th class="n">{t('report.head.size')}</th>
          <th>{t('report.head.copies')}</th>
        </tr>
      </thead>
      <tbody>
        {#each report.cards as card, index (index)}
          <tr>
            <td>{say(card.name)}</td>
            <td class="n">{card.clips}</td>
            <td class="n">{lengthText(card, say, true)}</td>
            <td class="n">{fileSize(card.bytes)}</td>
            <td>{say(card.copies)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if report.noted.length > 0}
      <h2>{t('report.noted')}</h2>
      <table>
        <thead>
          <tr>
            <th>{t('report.head.clip')}</th>
            <th>{t('report.head.card')}</th>
            <th>{t('report.head.timecode')}</th>
            <th class="words">{t('report.head.note')}</th>
          </tr>
        </thead>
        <tbody>
          {#each report.noted as { clip, card } (clip.path)}
            <tr>
              <td class="name">{fileName(clip.path)}</td>
              <td>{say(card)}</td>
              <td>{clip.facts.timecode ?? ''}</td>
              <td>
                {#if clip.good}<b>{t('find.good')}{clip.note ? '.' : ''}</b>{/if}
                {clip.note}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
    {#if report.ours > 0}
      <p class="as-of">{t('report.as_of', { when: momentText(looked) })}</p>
    {/if}
  </article>
{:else if clips.looking && clips.list === null}
  <p class="muted">{t('common.loading')}</p>
{/if}

<style>
  .head {
    flex-wrap: wrap;
  }
  .days {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 14px;
  }
  .days button[aria-pressed='true'] {
    font-weight: 600;
    color: var(--bg);
    background: var(--fg);
  }
  .top > p {
    margin-top: 12px;
  }
  /* A sheet of paper, white whatever the theme. */
  article {
    max-width: 780px;
    margin: 18px auto 0;
    padding: 30px 34px;
    border-radius: 4px;
    font-size: 13.5px;
    color: var(--fg);
    background: var(--bg);
  }
  article h1 {
    font-size: 30px;
    font-weight: 680;
  }
  dl {
    display: flex;
    flex-wrap: wrap;
    gap: 10px 30px;
    margin: 16px 0 20px;
    padding: 12px 0;
    border-block: 2px solid var(--fg);
  }
  dl div {
    display: flex;
    flex-direction: column;
  }
  dd {
    margin: 0;
    font-size: 21px;
    font-weight: 680;
    font-stretch: 108%;
    line-height: 1.25;
  }
  dt {
    color: var(--muted);
  }
  table {
    width: 100%;
    margin: 6px 0 22px;
    border-collapse: collapse;
  }
  th,
  td {
    padding: 6px 14px 6px 0;
    font-weight: 400;
    text-align: left;
    vertical-align: baseline;
    border-bottom: 1px solid var(--line);
  }
  th {
    font-size: 12px;
    color: var(--muted);
  }
  .n {
    text-align: right;
    white-space: nowrap;
  }
  .n + td:not(.n),
  .n + th:not(.n) {
    padding-left: 8px;
  }
  .words {
    width: 45%;
  }
  .name {
    overflow-wrap: anywhere;
  }
  .as-of {
    font-size: 12px;
    color: var(--muted);
  }
  @media (max-width: 760px) {
    article {
      padding: 18px 16px;
    }
    dl {
      gap: 8px 20px;
    }
    dd {
      font-size: 17px;
    }
    th,
    td {
      padding-right: 9px;
    }
  }
  @media print {
    .top {
      display: none;
    }
    article {
      max-width: none;
      margin: 0;
      padding: 0;
      background: none;
    }
    thead {
      display: table-header-group;
    }
    tr,
    dl {
      break-inside: avoid;
    }
    h2 {
      break-after: avoid;
    }
  }
  @page {
    margin: 15mm;
  }
</style>
