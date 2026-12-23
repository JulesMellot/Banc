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

<fieldset>
  <legend>{t('detect.title')}</legend>
  <small>{rules.length === 0 ? t('detect.none') : t('detect.hint')}</small>

  {#each rules as rule, index (index)}
    {@const problem = ruleProblem(os, rule)}
    <div class="rule">
      <div class="fields">
        <strong>{t(`detect.type.${rule.type}`)}</strong>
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
        {#if rule.type === 'ofx_bundle'}
          <label class="inline">
            <input
              type="checkbox"
              checked={rule.version !== null}
              onchange={(event) =>
                replace(index, { ...rule, version: event.currentTarget.checked ? version : null })}
            />
            {t('detect.check_version')}
          </label>
        {/if}
        {#if 'version' in rule && rule.version !== null}
          {@render field(t('detect.version'), rule.version, version, (text) =>
            replace(index, { ...rule, version: text.trim() }),
          )}
          <small>{t('detect.version_hint')}</small>
        {:else}
          <small>{t('detect.any_version')}</small>
        {/if}
        {#if problem}<small class="problem" role="alert">{t(problem)}</small>{/if}
      </div>
      <button type="button" class="small ghost danger" onclick={() => remove(index)}>
        {t('detect.remove')}
      </button>
    </div>
  {/each}

  {#if rules.length < MAX_RULES}
    <div class="add">
      {#each ruleTypes(os) as type (type)}
        <button type="button" class="small" onclick={() => add(type)}>
          + {t(`detect.type.${type}`)}
        </button>
      {/each}
    </div>
  {/if}
</fieldset>

<style>
  fieldset {
    grid-column: 1 / -1;
    display: grid;
    gap: 0.6rem;
    margin: 0;
    padding: 0.75rem;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
  }
  legend {
    padding: 0 0.35rem;
    font-weight: 550;
  }
  .rule {
    display: flex;
    align-items: start;
    gap: 0.75rem;
    padding-top: 0.6rem;
    border-top: 1px solid var(--border);
  }
  .fields {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 0.5rem;
  }
  .inline {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-weight: 450;
  }
  .problem {
    color: var(--bad);
  }
  .add {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }
</style>
