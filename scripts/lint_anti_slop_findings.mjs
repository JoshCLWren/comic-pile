/**
 * Finding identities for the diff-based anti-slop ratchet in
 * scripts/lint_anti_slop.mjs (see that file for the ratchet design).
 * An identity is (rule id, file path, enclosing anchor, discriminator),
 * where the discriminator hashes the flagged call's whitespace-normalized
 * source text, so line moves keep the identity and code changes do not.
 */
import {createHash} from 'node:crypto';

export const NO_MODULE_MOCKING_RULE = 'anti-slop/no-module-mocking';

export const OBJECT_NAMES = ['vi', 'jest'];
const METHOD_NAMES = ['mock', 'doMock', 'unstable_mockModule'];

export function escapeRegExp(text) {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/** Local names bound to the test-framework objects via renamed imports. */
export function findImportedMockAliases(text) {
  const aliases = new Set();
  const importPattern = /import\s*\{([^}]*)\}\s*from\s*['"]([^'"]+)['"]/g;
  for (const match of text.matchAll(importPattern)) {
    const source = match[2];
    for (const rawSpecifier of match[1].split(',')) {
      const specifier = rawSpecifier.trim();
      if (!specifier) continue;
      const parts = specifier.split(/\s+as\s+/);
      const imported = parts[0].trim();
      const local = (parts[1] ?? parts[0]).trim();
      const canonical =
        (source === 'vitest' && imported === 'vi') ||
        (source === '@jest/globals' && imported === 'jest');
      if (canonical && local) aliases.add(local);
    }
  }
  return [...aliases];
}

function mockCallPatternSource(names) {
  const alternation = [...new Set(names)].map(escapeRegExp).join('|');
  const methods = METHOD_NAMES.join('|');
  return String.raw`\b(?:${alternation})\s*(?:\.\s*(?:${methods})|\[\s*['"](?:${methods})['"]\s*\])\s*\(`;
}

/** ERE form of the same pattern for `git grep -E` (no non-capturing groups). */
export function mockCallPatternSourceForGit(names) {
  const alternation = [...new Set(names)].map(escapeRegExp).join('|');
  const methods = METHOD_NAMES.join('|');
  return String.raw`\b(${alternation})[[:space:]]*(\.(${methods})|\[[[:space:]]*["'](${methods})["'][[:space:]]*\])[[:space:]]*\(`;
}

/** Blank comments with spaces (length preserved, so offsets stay valid). */
export function blankComments(text) {
  const chars = [...text];
  let mode = 'code';
  for (let index = 0; index < chars.length; index += 1) {
    const char = chars[index];
    const next = chars[index + 1];
    if (mode === 'code') {
      if (char === '/' && next === '/') {
        mode = 'line';
      } else if (char === '/' && next === '*') {
        mode = 'block';
      } else if (char === "'") {
        mode = 'single';
      } else if (char === '"') {
        mode = 'double';
      } else if (char === '`') {
        mode = 'template';
      }
      continue;
    }
    if (mode === 'line') {
      if (char === '\n') mode = 'code';
      else chars[index] = ' ';
    } else if (mode === 'block') {
      if (char === '*' && next === '/') {
        chars[index] = ' ';
        chars[index + 1] = ' ';
        index += 1;
        mode = 'code';
      } else if (char !== '\n') {
        chars[index] = ' ';
      }
    } else if (char === '\\') {
      index += 1;
    } else if (
      (mode === 'single' && char === "'") ||
      (mode === 'double' && char === '"') ||
      (mode === 'template' && char === '`')
    ) {
      mode = 'code';
    }
  }
  return chars.join('');
}

function unescapeAnchorText(raw) {
  return raw.replace(/\\(.)/g, '$1').replace(/\s+/g, ' ').trim();
}

/** Test/symbol declarations that can anchor a finding, in source order. */
export function findAnchors(blankedText) {
  const anchors = [];
  const testPattern =
    /\b(describe|it|test|context|specify)(?:\s*\.\s*[A-Za-z_$][\w$]*)*\s*\(\s*(['"`])((?:\\.|(?!\2)[^\\])*)\2/g;
  for (const match of blankedText.matchAll(testPattern)) {
    anchors.push({index: match.index, anchor: `${match[1]}:${unescapeAnchorText(match[3])}`});
  }
  const eachPattern =
    /\b(describe|it|test|context|specify)(?:\s*\.\s*[A-Za-z_$][\w$]*)*\s*\.\s*each\s*\((?:[^()]|\([^()]*\))*\)\s*\(\s*(['"`])((?:\\.|(?!\2)[^\\])*)\2/g;
  for (const match of blankedText.matchAll(eachPattern)) {
    anchors.push({index: match.index, anchor: `${match[1]}.each:${unescapeAnchorText(match[3])}`});
  }
  const declarationPatterns = [
    [/\bfunction\s*\*?\s*([A-Za-z_$][\w$]*)\s*\(/g, 'function'],
    [/\bclass\s+([A-Za-z_$][\w$]*)/g, 'class'],
    [
      /\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*(?:async\s*)?(?:function\b|\([^)]*\)\s*=>|[A-Za-z_$][\w$]*\s*=>)/g,
      'symbol',
    ],
  ];
  for (const [pattern, kind] of declarationPatterns) {
    for (const match of blankedText.matchAll(pattern)) {
      anchors.push({index: match.index, anchor: `${kind}:${match[1]}`});
    }
  }
  anchors.sort((a, b) => a.index - b.index);
  return anchors;
}

function parseFirstStringArgument(textAfterOpenParen) {
  const match = /^\s*(['"`])((?:\\.|(?!\1)[^\\])*)\1/.exec(textAfterOpenParen);
  return match ? unescapeAnchorText(match[2]) : '';
}

export function identityKey(identity) {
  return [identity.rule, identity.file, identity.anchor, identity.discriminator].join('\0');
}

export function formatIdentity(identity) {
  const specifier = identity.specifier || '(dynamic)';
  return `${identity.rule} ${identity.file} [${identity.anchor}] ${specifier} #${identity.discriminator}`;
}

/** Blank string/template contents with spaces (length preserved). */
function blankStrings(text) {
  const chars = [...text];
  let quote = null;
  for (let index = 0; index < chars.length; index += 1) {
    const char = chars[index];
    if (quote === null) {
      if (char === "'" || char === '"' || char === '`') quote = char;
      continue;
    }
    if (char === '\\') {
      chars[index] = ' ';
      if (index + 1 < chars.length && chars[index + 1] !== '\n') chars[index + 1] = ' ';
      index += 1;
    } else if (char === quote) {
      quote = null;
    } else if (char !== '\n') {
      chars[index] = ' ';
    }
  }
  return chars.join('');
}

/**
 * End offset of the call whose opening paren is at `openParenIndex`,
 * matched on a string-blanked copy so parens in literals do not count.
 * Falls back to a bounded slice when the text is unbalanced.
 */
function callEndOffset(structureText, openParenIndex) {
  let depth = 0;
  for (let index = openParenIndex; index < structureText.length; index += 1) {
    const char = structureText[index];
    if (char === '(') depth += 1;
    else if (char === ')') {
      depth -= 1;
      if (depth === 0) return index;
    }
  }
  return Math.min(structureText.length - 1, openParenIndex + 512);
}

/** Whitespace-insensitive discriminator for one flagged call. */
function callDiscriminator(blankedText, structureText, matchIndex, matchLength) {
  const openParenIndex = matchIndex + matchLength - 1;
  const end = callEndOffset(structureText, openParenIndex);
  const snippet = blankedText.slice(matchIndex, end + 1).replace(/\s+/g, ' ').trim();
  return createHash('sha256').update(`${NO_MODULE_MOCKING_RULE}\0${snippet}`).digest('hex').slice(0, 16);
}

/**
 * Module-mocking findings in one file's text, as stable identities:
 * (rule id, file path, enclosing anchor, discriminator). The mocked
 * specifier is kept on the object for failure messages only; it is already
 * inside the discriminator's snippet hash.
 */
export function moduleMockingIdentities(text, filePath) {
  const blanked = blankComments(text);
  const structure = blankStrings(blanked);
  const names = [...OBJECT_NAMES, ...findImportedMockAliases(blanked)];
  const pattern = new RegExp(mockCallPatternSource(names), 'g');
  const anchors = findAnchors(blanked);
  const identities = [];
  for (const match of blanked.matchAll(pattern)) {
    let anchor = '<top-level>';
    for (const candidate of anchors) {
      if (candidate.index >= match.index) break;
      anchor = candidate.anchor;
    }
    const specifier = parseFirstStringArgument(blanked.slice(match.index + match[0].length));
    const discriminator = callDiscriminator(blanked, structure, match.index, match[0].length);
    identities.push({rule: NO_MODULE_MOCKING_RULE, file: filePath, anchor, specifier, discriminator});
  }
  return identities;
}

/** Count module-mocking calls in one file's text (rule-covered forms). */
export function countModuleMockCalls(text) {
  return moduleMockingIdentities(text, '<text>').length;
}

function countIdentities(identities) {
  const counts = new Map();
  for (const identity of identities) {
    const key = identityKey(identity);
    const existing = counts.get(key);
    if (existing) existing.headCount += 1;
    else counts.set(key, {identity, baseCount: 0, headCount: 1});
  }
  return counts;
}

/**
 * Multiset comparison per identity. `added` entries (head multiplicity
 * above base) are ratchet violations; `removed` entries are reported for
 * context and never fail on their own.
 */
export function compareFindingMultisets(baseIdentities, headIdentities) {
  const combined = countIdentities(headIdentities);
  for (const identity of baseIdentities) {
    const key = identityKey(identity);
    const existing = combined.get(key);
    if (existing) existing.baseCount += 1;
    else combined.set(key, {identity, baseCount: 1, headCount: 0});
  }
  const added = [];
  const removed = [];
  for (const entry of combined.values()) {
    if (entry.headCount > entry.baseCount) added.push(entry);
    else if (entry.headCount < entry.baseCount) removed.push(entry);
  }
  const byKey = (a, b) => identityKey(a.identity).localeCompare(identityKey(b.identity));
  added.sort(byKey);
  removed.sort(byKey);
  return {added, removed};
}

/** Translate base identity paths through whole-file renames (git -M pairs). */
export function applyFileRenames(identities, renameMap) {
  if (!renameMap || renameMap.size === 0) return identities;
  return identities.map((identity) =>
    renameMap.has(identity.file) ? {...identity, file: renameMap.get(identity.file)} : identity,
  );
}

