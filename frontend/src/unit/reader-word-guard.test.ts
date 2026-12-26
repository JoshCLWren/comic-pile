import { existsSync, readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import {
  findReaderWord,
  isReaderAttribute,
  readerWordMessage,
} from '../../eslint-rules/reader-word-guard'
import { LEGACY_READER_WORD_FILES } from '../../eslint-rules/reader-word-legacy-files'
import { READER_WORDS } from '../copy/readerWords'

/**
 * Issue #7834: one approved word list, and a lint check that keeps code
 * jargon out of text readers see.
 */
describe('reader word guard', () => {
  it.each([
    ['Thread Details', 'Thread', 'series'],
    ['Roll candidates', 'candidates', 'comics in this roll, or can be rolled'],
    ['Pool details', 'Pool', 'comics in this roll, or can be rolled'],
    ['No issue is eligible right now.', 'eligible', 'comics in this roll, or can be rolled'],
    ['Manage dependencies', 'dependencies', 'read first'],
    ['No dependency gates in this range', 'dependency', 'read first'],
    ['Retry reading\n  boundaries', 'reading\n  boundaries', 'reading order'],
    ['Mapping Results', 'Mapping', 'ComicVine match'],
    ['Identity mapped', 'mapped', 'ComicVine match'],
    ['Search global CBL sources', 'CBL', 'shared reading lists (keep ".cbl" only for the file)'],
    ['missing creator metadata', 'metadata', 'creator info, or comic details'],
  ])('flags %j', (text, found, use) => {
    expect(findReaderWord(text)).toEqual({ found, use })
  })

  it.each([
    'Snooze and roll again',
    'Pick a ComicVine match',
    'Import a .cbl file',
    'Export reading-list.cbl',
    'Your next comic',
    'Read first: Daredevil #1',
    'Threadbare cover',
    'Gateway Comics',
  ])('allows %j', (text) => {
    expect(findReaderWord(text)).toBeNull()
  })

  it('names the word list in its message', () => {
    expect(readerWordMessage({ found: 'Thread', use: 'series' })).toBe(
      'Readers see "Thread" here. Use "series" instead (word list: src/copy/readerWords.ts, #7834).',
    )
  })

  it('checks reader-facing attributes only', () => {
    expect(isReaderAttribute('aria-label')).toBe(true)
    expect(isReaderAttribute('title')).toBe(true)
    expect(isReaderAttribute('placeholder')).toBe(true)
    expect(isReaderAttribute('data-testid')).toBe(false)
    expect(isReaderAttribute('className')).toBe(false)
  })

  it('keeps every approved pair in one list with no repeated word', () => {
    const avoided = READER_WORDS.flatMap((word) => word.avoid.map((avoid) => avoid.toLowerCase()))
    expect(new Set(avoided).size).toBe(avoided.length)
    for (const word of READER_WORDS) {
      expect(word.use.trim()).not.toBe('')
    }
  })

  it('lists only exempt files that exist and still show a listed word', () => {
    const frontendRoot = resolve(__dirname, '../..')
    for (const file of LEGACY_READER_WORD_FILES) {
      const path = resolve(frontendRoot, file)
      expect(existsSync(path), `${file} no longer exists; remove it from the exemption list`).toBe(true)
      const source = readFileSync(path, 'utf8')
      expect(findReaderWord(source), `${file} shows no listed word; remove it from the exemption list`).not.toBeNull()
    }
  })
})
