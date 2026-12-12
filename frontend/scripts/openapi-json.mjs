/**
 * JSON helpers shared by the OpenAPI snapshot and frontend type generators.
 *
 * JSON floats with a fractional part (`0.0`, `1.5`) would lose their literal
 * form through JS numbers. They are carried as marker strings and restored on
 * render so generated output stays byte-identical to the canonical snapshot.
 */
const FLOAT_MARK = '\u0000float:';
// Alternation: a whole string literal is consumed first (and left untouched),
// so decimals inside string contents are never rewritten.
const FLOAT_RE = /"(?:[^"\\]|\\.)*"|-?\d+\.\d+(?:[eE][-+]?\d+)?/g;

const tag = (value) => Object.prototype.toString.call(value);

export const isString = (value) => tag(value) === '[object String]';
export const isObject = (value) => value !== null && tag(value) === '[object Object]';
export const isMarkedFloat = (value) => isString(value) && value.startsWith(FLOAT_MARK);
export const markedFloatText = (value) => value.slice(FLOAT_MARK.length);

/**
 * Parse JSON while preserving the literal text of fractional numbers.
 *
 * @param {string} text - JSON source.
 * @returns {unknown} Parsed document with floats marked as strings.
 */
export function parseJsonPreservingFloats(text) {
  const marked = text.replace(FLOAT_RE, (match) =>
    match.startsWith('"') ? match : `"\\u0000float:${match}"`,
  );
  return JSON.parse(marked);
}

/**
 * Recursively sort object keys so rendered output is deterministic.
 *
 * @param {unknown} value - Parsed JSON value.
 * @returns {unknown} Value with sorted object keys.
 */
export function sortKeysDeep(value) {
  if (Array.isArray(value)) return value.map(sortKeysDeep);
  if (isObject(value)) {
    return Object.fromEntries(Object.keys(value).sort().map((key) => [key, sortKeysDeep(value[key])]));
  }
  return value;
}

/**
 * Render a parsed OpenAPI document as canonical two-space JSON.
 *
 * @param {unknown} schema - Parsed OpenAPI document.
 * @returns {string} Canonical JSON with a trailing newline.
 */
export function renderOpenapiSchema(schema) {
  const text = JSON.stringify(sortKeysDeep(schema), null, 2);
  const restored = text.replace(/"\\u0000float:([^"]+)"/g, '$1');
  return `${restored}\n`;
}
