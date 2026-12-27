/**
 * Reader word guard (issue #7834).
 *
 * Readers kept seeing words from the code, such as "thread", "candidates" and
 * "CBL". Earlier cleanups fixed single screens (#1305, #2212, #2213, #3516),
 * and the words came back. This module checks reader-visible text against the
 * one approved word list in `src/copy/readerWords.ts`.
 *
 * It is the single source of truth shared by the eslint rule in
 * `frontend/eslint.config.ts` and the vitest coverage in
 * `src/unit/reader-word-guard.test.ts`.
 */
import { READER_WORDS, type ReaderWord } from '../src/copy/readerWords.ts'

/** Attributes whose string value a reader sees or hears. */
export const READER_ATTRIBUTES: ReadonlySet<string> = new Set([
  'alt',
  'aria-description',
  'aria-label',
  'aria-placeholder',
  'aria-roledescription',
  'aria-valuetext',
  'label',
  'placeholder',
  'title',
])

/** A listed word found in reader-visible text. */
export type ReaderWordFinding = {
  /** The text as it appears in the source. */
  found: string
  /** The approved plain word to use instead. */
  use: string
}

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

/**
 * Builds one whole-word, any-case pattern for an avoided word. A trailing "s"
 * covers simple plurals. A word that follows a dot is a file extension, such
 * as ".cbl", and is allowed.
 */
function avoidPattern(word: string): RegExp {
  const body = escapeRegExp(word).replace(/ /g, '\\s+')
  return new RegExp(`(?<![.\\w])${body}s?(?![\\w])`, 'i')
}

const PATTERNS: readonly { pattern: RegExp; word: ReaderWord }[] = READER_WORDS.flatMap((word) =>
  word.avoid.map((avoid) => ({ pattern: avoidPattern(avoid), word })),
)

/** Returns the first listed word in `text`, or `null` when the text is plain. */
export function findReaderWord(text: string): ReaderWordFinding | null {
  for (const { pattern, word } of PATTERNS) {
    const match = pattern.exec(text)
    if (match !== null) {
      return { found: match[0], use: word.use }
    }
  }
  return null
}

/** The lint message for one finding. */
export function readerWordMessage(finding: ReaderWordFinding): string {
  return `Readers see "${finding.found}" here. Use "${finding.use}" instead (word list: src/copy/readerWords.ts, #7834).`
}

/** True when `name` is an attribute whose string value a reader sees or hears. */
export function isReaderAttribute(name: string): boolean {
  return READER_ATTRIBUTES.has(name)
}
