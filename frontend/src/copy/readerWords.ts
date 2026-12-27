/**
 * Reader words (issue #7834): the one place that pairs code jargon with the
 * plain word readers see. The owner approved every pair on 2026-12-22.
 *
 * `frontend/eslint-rules/reader-word-guard.ts` reads this list. It fails lint
 * when a listed word appears in text a reader sees: JSX text, template text and
 * the string value of a reader-facing attribute such as `aria-label` or
 * `title`. Code names, routes, API fields and comments are not checked.
 *
 * Kept as plain words: "Snooze", "die", "roll" and "ComicVine". "Queue" moves
 * to "My Comics" under #7831, so it is not listed here yet.
 */

/** One approved pair: the words to avoid and the plain word to use instead. */
export type ReaderWord = {
  /** Words readers should not see. Matched as whole words, any case, with plurals. */
  avoid: readonly string[]
  /** The plain words to use instead. */
  use: string
}

export const READER_WORDS: readonly ReaderWord[] = [
  { avoid: ['candidate', 'pool', 'eligible'], use: 'comics in this roll, or can be rolled' },
  { avoid: ['thread'], use: 'series' },
  { avoid: ['dependency', 'dependencies', 'prerequisite', 'gate'], use: 'read first' },
  { avoid: ['reading boundary', 'reading boundaries', 'continuity'], use: 'reading order' },
  { avoid: ['mapping', 'mapped', 'identity', 'identities'], use: 'ComicVine match' },
  { avoid: ['CBL'], use: 'shared reading lists (keep ".cbl" only for the file)' },
  { avoid: ['metadata'], use: 'creator info, or comic details' },
  { avoid: ['lower bound', 'lower bounds', 'exhaustive'], use: 'the real number may be higher' },
  { avoid: ['queue'], use: 'my comics' },
]
