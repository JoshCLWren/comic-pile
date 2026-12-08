import { describe, expect, it } from 'vitest'
import { stripIssueNumberSuffix } from '../utils/comicVineSeriesSearch'

describe('stripIssueNumberSuffix', () => {
  it('strips trailing issue number suffix', () => {
    expect(stripIssueNumberSuffix('Astonishing X-Men #1')).toBe('Astonishing X-Men')
    expect(stripIssueNumberSuffix('Batman #126')).toBe('Batman')
    expect(stripIssueNumberSuffix('Ultimate Spider-Man #1')).toBe('Ultimate Spider-Man')
  })

  it('preserves series names without issue number suffix', () => {
    expect(stripIssueNumberSuffix('Astonishing X-Men')).toBe('Astonishing X-Men')
    expect(stripIssueNumberSuffix('Batman')).toBe('Batman')
    expect(stripIssueNumberSuffix('Saga')).toBe('Saga')
  })

  it('handles null and undefined', () => {
    expect(stripIssueNumberSuffix(null)).toBe('')
    expect(stripIssueNumberSuffix(undefined)).toBe('')
  })

  it('handles empty string', () => {
    expect(stripIssueNumberSuffix('')).toBe('')
    expect(stripIssueNumberSuffix('   ')).toBe('')
  })

  it('does not strip hashes in series names', () => {
    // These are valid titles that happen to contain #
    expect(stripIssueNumberSuffix('The Amazing Spider-Man #1')).toBe('The Amazing Spider-Man #1')
    expect(stripIssueNumberSuffix('X-Men #1')).toBe('X-Men #1')
  })

  it('handles whitespace', () => {
    expect(stripIssueNumberSuffix('  Batman #1  ')).toBe('Batman')
    expect(stripIssueNumberSuffix('Batman  #1')).toBe('Batman')
  })

  it('only strips numeric issue numbers', () => {
    // Non-numeric suffix with # is preserved
    expect(stripIssueNumberSuffix('Series #issue')).toBe('Series #issue')
    expect(stripIssueNumberSuffix('Series #a')).toBe('Series #a')
  })
})