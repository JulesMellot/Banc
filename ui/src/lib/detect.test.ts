import { describe, expect, it } from 'vitest';

import type { DetectRule, Os, Package } from './api';
import {
  blankRule,
  cleanKey,
  cleanPath,
  followVersion,
  packagesToFix,
  rulesFor,
  ruleProblem,
  ruleText,
  ruleTypes,
} from './detect';
import fr from './i18n/fr.json';
import { blankBuild } from './manifest';

const SYSTEMS: Os[] = ['macos', 'windows', 'linux'];
const file = (path: string): DetectRule => ({ type: 'file_exists', path });

describe('detection rules', () => {
  it('has a text for every rule, field and problem', () => {
    for (const os of SYSTEMS) {
      for (const type of ruleTypes(os)) {
        const rule = blankRule(type, '1.0');
        expect(fr).toHaveProperty([`detect.type.${type}`]);
        expect(fr).toHaveProperty([ruleText(rule).key]);
        const problem = ruleProblem(os, rule);
        expect(problem, type).not.toBeNull();
        expect(fr).toHaveProperty([problem ?? '']);
      }
    }
    expect(fr).toHaveProperty(['detect.says.ofx_bundle']);
    for (const key of ['bad_value', 'bad_version']) {
      expect(fr).toHaveProperty([`detect.${key}`]);
    }
  });

  it('keeps the rules of the system only', () => {
    const rules = [blankRule('registry', '1'), blankRule('font', '1')];
    expect(rulesFor('windows', rules)).toEqual(rules);
    expect(rulesFor('macos', rules)).toEqual([rules[1]]);
    expect(rulesFor('linux', undefined)).toEqual([]);
  });

  it('accepts a full path of the system', () => {
    expect(ruleProblem('macos', file('/Applications/A b.app'))).toBeNull();
    expect(ruleProblem('windows', file('C:\\Program Files\\Glow\\glow.dll'))).toBeNull();
    for (const path of ['', '/', '~/a', '/a/../b', '/a//b', 'C:\\a', '/a\nb']) {
      expect(ruleProblem('linux', file(path)), path).toBe('detect.bad_path.unix');
    }
    const wrong = ['C:\\', '\\\\server\\a', '%APPDATA%\\a', 'C:\\a*', 'C:/a', 'C:\\a\\..\\b'];
    for (const path of wrong) {
      expect(ruleProblem('windows', file(path)), path).toBe('detect.bad_path.windows');
    }
  });

  it('checks names, keys and versions', () => {
    const registry = (key: string, version = '1'): DetectRule => ({
      type: 'registry',
      key,
      value: 'DisplayVersion',
      version,
    });
    expect(ruleProblem('windows', registry('SOFTWARE\\Vendor\\Glow'))).toBeNull();
    for (const key of ['SOFTWARE', 'SAM\\SAM', 'SOFTWARE\\\\Glow', 'HKCU\\SOFTWARE\\Glow']) {
      expect(ruleProblem('windows', registry(key)), key).toBe('detect.bad_key');
    }
    expect(ruleProblem('windows', registry('SOFTWARE\\Glow', ' '))).toBe('detect.bad_version');
    const ofx = (name: string, version: string | null): DetectRule => ({
      type: 'ofx_bundle',
      name,
      version,
    });
    expect(ruleProblem('linux', ofx('Glow.ofx.bundle', null))).toBeNull();
    expect(ruleProblem('linux', ofx('Glow.ofx.bundle', ''))).toBe('detect.bad_version');
    expect(ruleProblem('linux', ofx('Glow', null))).toBe('detect.bad_ofx');
    expect(ruleProblem('linux', ofx('a/Glow.ofx.bundle', null))).toBe('detect.bad_ofx');
    expect(ruleProblem('macos', { type: 'font', name: 'Inter.OTF' })).toBeNull();
    expect(ruleProblem('macos', { type: 'font', name: 'Inter' })).toBe('detect.bad_font');
  });

  it('takes what people paste', () => {
    expect(cleanPath(' "C:\\Program Files\\Glow" ')).toBe('C:\\Program Files\\Glow');
    expect(cleanPath('/Library/Glow.app/')).toBe('/Library/Glow.app');
    expect(cleanKey('Ordinateur\\HKEY_LOCAL_MACHINE\\SOFTWARE\\Glow\\')).toBe('SOFTWARE\\Glow');
  });

  it('follows the version of the package', () => {
    const item: Package = {
      id: 'glow',
      version: '1.0',
      required: true,
      builds: [
        {
          ...blankBuild('windows'),
          detect: [
            blankRule('registry', '1.0'),
            blankRule('registry', '7'),
            blankRule('ofx_bundle', '1.0'),
            blankRule('font', '1.0'),
          ],
        },
      ],
    };
    followVersion(item, '2.0');
    expect(item.version).toBe('2.0');
    const versions = item.builds[0]?.detect?.map((rule) => 'version' in rule && rule.version);
    expect(versions).toEqual(['2.0', '7', null, false]);
    expect(packagesToFix([item])).toEqual([0]);
    expect(packagesToFix([{ ...item, builds: [blankBuild()] }])).toEqual([]);
  });

  it('says a rule in words', () => {
    expect(ruleText({ type: 'ofx_bundle', name: 'A.ofx.bundle', version: null })).toEqual({
      key: 'detect.says.ofx_bundle_any',
      values: { name: 'A.ofx.bundle', version: '' },
    });
  });
});
