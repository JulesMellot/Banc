<!-- The home page: what Banc is, one day of a team, and what it changes. -->
<script lang="ts">
  import { homeText } from '../lib/i18n/home';
  import { keepLanguage, LANGUAGES, readLanguage, type Language } from '../lib/language';
  import Day from './Day.svelte';
  import Parts from './Parts.svelte';

  const NAMES: Record<Language, string> = { fr: 'Français', en: 'English' };
  const REPOSITORY = 'https://github.com/JulesMellot/Banc';
  /** The guide that each language has. */
  const GUIDES: Record<Language, string> = {
    fr: 'docs/guides/administrateur.md',
    en: 'packaging/server/README.md',
  };

  let language = $state(readLanguage());
  const t = $derived(homeText(language));

  $effect(() => {
    document.documentElement.lang = language;
    document.title = t('site.title');
  });

  function choose(one: Language) {
    language = one;
    keepLanguage(one);
  }
</script>

<div class="page">
  <header>
    <span class="brand"><img src="./favicon.svg" alt="" width="28" height="28" />Banc</span>
    <div class="languages" role="group" aria-label={t('site.language')}>
      {#each LANGUAGES as one (one)}
        <button lang={one} aria-pressed={language === one} onclick={() => choose(one)}>
          {NAMES[one]}
        </button>
      {/each}
    </div>
  </header>

  <main>
    <Day {t}>
      <h1><span>{t('site.heading.1')}</span> <span>{t('site.heading.2')}</span></h1>
      <p class="lead">{t('site.lead')}</p>
      <div class="ways">
        <a class="primary" href="{REPOSITORY}/blob/main/{GUIDES[language]}" rel="noreferrer">
          {t('site.team')}
        </a>
        <a href={REPOSITORY} rel="noreferrer">{t('site.source')}</a>
      </div>
    </Day>
    <Parts {t} />
  </main>

  <footer>
    <p>{t('site.foot.invited')}</p>
    <p>{t('site.foot.state')}</p>
  </footer>
</div>

<style>
  .page {
    max-width: 1240px;
    margin: 0 auto;
    padding-inline: clamp(18px, 4vw, 40px);
    font-size: 15px;
    line-height: 1.5;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 24px;
    padding-block: 18px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 18px;
    font-weight: 700;
    font-stretch: 118%;
  }
  .languages {
    display: flex;
    gap: 4px;
  }
  .languages button {
    background: none;
    color: var(--muted);
  }
  .languages button:hover {
    color: var(--fg);
  }
  .languages [aria-pressed='true'] {
    color: var(--fg);
    background: var(--raised);
  }

  h1 {
    font-size: clamp(26px, 2.75vw, 38px);
    font-weight: 700;
    font-stretch: 116%;
    line-height: 1.08;
    letter-spacing: -0.015em;
    text-wrap: balance;
    overflow-wrap: normal;
  }
  h1 span {
    display: block;
  }
  .lead {
    max-width: 34em;
    font-size: 17px;
  }
  .ways {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }
  .ways a {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-height: 44px;
    padding-inline: 18px;
    font-weight: 600;
    color: var(--fg);
    text-decoration: none;
    background: var(--raised);
    border-radius: var(--radius);
  }
  .ways a:hover {
    background: var(--line);
  }
  .ways .primary {
    color: var(--on-accent);
    background: var(--accent);
  }
  .ways .primary:hover {
    background: var(--accent-over);
  }
  footer {
    display: grid;
    justify-content: start;
    gap: 4px;
    margin-top: 96px;
    padding-block: 24px 40px;
    font-size: 14px;
    color: var(--muted);
    border-top: 1px solid var(--line);
  }
  @media (max-width: 480px) {
    .ways a {
      width: 100%;
    }
  }
</style>
