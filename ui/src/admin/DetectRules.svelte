<script lang="ts">
  import type { DetectRule, Os } from '../lib/api';
  import {
    blankRule,
    cleanKey,
    cleanPath,
    MAX_RULES,
    ruleProblem,
    type RuleType,
    ruleTypes,
  } from '../lib/detect';
  import { t } from '../lib/i18n';

  let {
    os,
    version,
    rules,
    onChange,
  }: {
    os: Os;
    /** The version of the package, for a new rule. */
    version: string;
    rules: DetectRule[];
    onChange: (rules: DetectRule[]) => void;
  } = $props();

  /** Opened by the person, or to show what is wrong. */
  let open = $state(false);
  const wrong = $derived(rules.some((rule) => ruleProblem(os, rule) !== null));

  const unix = $derived(os === 'macos' ? '/Library/…' : '/opt/…');
  const pathExample = $derived(os === 'windows' ? 'C:\\Program Files\\…' : unix);

  function add(type: RuleType) {
    onChange([...rules, blankRule(type, version)]);
  }

  function replace(index: number, rule: DetectRule) {
    onChange(rules.map((other, at) => (at === index ? rule : other)));
  }

  function remove(index: number) {
    onChange(rules.filter((_, at) => at !== index));
  }
</script>

{#snippet field(label: string, value: string, example: string, change: (text: string) => void)}
  <label>
    {label}
    <input
      {value}
      placeholder={example}
      autocomplete="off"
      spellcheck="false"
      onchange={(event) => change(event.currentTarget.value)}
    />
  </label>
{/snippet}

<details open={open || wrong} ontoggle={(event) => (open = event.currentTarget.open)}>
  <summary>
    {t('detect.title')}
    <small>{t(rules.length > 0 ? 'detect.count' : 'detect.count_none', { n: rules.length })}</small>
  </summary>
  <div class="stack">
    <p class="muted">{t(rules.length === 0 ? 'detect.none' : 'detect.hint')}</p>

    {#each rules as rule, index (index)}
      {const problem = $derived(ruleProblem(os, rule))}
      <fieldset>
        <legend>{t(`detect.type.${rule.type}`)}</legend>
        <div class="fields">
          {#if rule.type === 'file_exists' || rule.type === 'bundle_version'}
            {@render field(t('detect.path'), rule.path, pathExample, (text) =>
              replace(index, { ...rule, path: cleanPath(text) }),
            )}
          {:else if rule.type === 'registry'}
            {@render field(t('detect.key'), rule.key, 'SOFTWARE\\…', (text) =>
              replace(index, { ...rule, key: cleanKey(text) }),
            )}
            {@render field(t('detect.value'), rule.value, 'DisplayVersion', (text) =>
              replace(index, { ...rule, value: text.trim() }),
            )}
          {:else}
            {@render field(
              t('detect.name'),
              rule.name,
              rule.type === 'font' ? 'Inter.ttf' : 'Glow.ofx.bundle',
              (text) => replace(index, { ...rule, name: text.trim() }),
            )}
          {/if}
          {#if 'version' in rule && rule.version !== null}
            {@render field(t('detect.version'), rule.version, version, (text) =>
              replace(index, { ...rule, version: text.trim() }),
            )}
          {/if}
        </div>
        {#if rule.type === 'ofx_bundle'}
          <label class="check">
            <input
              type="checkbox"
              checked={rule.version !== null}
              onchange={(event) =>
                replace(index, { ...rule, version: event.currentTarget.checked ? version : null })}
            />
            {t('detect.check_version')}
          </label>
        {/if}
        <small>
          {t(
            'version' in rule && rule.version !== null
              ? 'detect.version_hint'
              : 'detect.any_version',
          )}
        </small>
        {#if problem}<p role="alert">{t(problem)}</p>{/if}
        <button type="button" class="link" onclick={() => remove(index)}>
          {t('detect.remove')}
        </button>
      </fieldset>
    {/each}

    {#if rules.length < MAX_RULES}
      <label>
        {t('detect.add')}
        <select
          value=""
          onchange={(event) => {
            const type = event.currentTarget.value as RuleType | '';
            event.currentTarget.value = '';
            if (type !== '') {
              add(type);
            }
          }}
        >
          <option value="">{t('candidate.choose')}</option>
          {#each ruleTypes(os) as type (type)}
            <option value={type}>{t(`detect.type.${type}`)}</option>
          {/each}
        </select>
      </label>
    {/if}
  </div>
</details>

<style>
  details {
    margin-top: 14px;
  }
  .stack {
    padding: 8px 0 6px;
  }
  fieldset {
    justify-items: start;
    width: 100%;
    padding-bottom: 12px;
    border-bottom: 1px solid var(--line);
  }
  fieldset .fields {
    width: 100%;
  }
</style>
