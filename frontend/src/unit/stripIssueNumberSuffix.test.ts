import { describe, expect, it } from 'vitest'
import { stripIssueNumberSuffix } from '../utils/comicVineSeriesSearch'

describe('stripIssueNumberSuffix', () => {
  it('strips trailing issue number suffix', () => {
    expect(stripIssueNumberSuffix('Astonishing X-Men #1')).toBe('Astonishing X-Men')
    expect(stripIssueNumberSuffix('Batman #126')).toBe('Batman')
    expect(stripIssueNumberSuffix('Ultimate Spider-Man #1')).toBe('Ultimate Spider-Man')
    expect(stripIssueNumberSuffix('X-Men #1')).toBe('X-Men')
  })

  it('preserves series names without issue number suffix', () => {
    expect(stripIssueNumberSuffix('Astonishing X-Men')).toBe('Astonishing X-Men')
    expect(stripIssueNumberSuffix('Batman')).toBe('Batman')
    expect(stripIssueNumberSuffix('Saga')).toBe('Saga')
    expect(stripIssueNumberSuffix('The Walking Dead')).toBe('The Walking Dead')
  })

  it('handles null and undefined', () => {
    expect(stripIssueNumberSuffix(null)).toBe('')
    expect(stripIssueNumberSuffix(undefined)).toBe('')
  })

  it('handles empty string', () => {
    expect(stripIssueNumberSuffix('')).toBe('')
    expect(stripIssueNumberSuffix('   ')).toBe('')
  })

  it('handles whitespace in series names', () => {
    expect(stripIssueNumberSuffix('  Batman #1  ')).toBe('Batman')
    expect(stripIssueNumberSuffix('Batman  #1')).toBe('Batman')
  })

  it('only strips numeric issue numbers', () => {
    // Non-numeric suffix with # is preserved (though this shouldn't occur in real data)
    expect(stripIssueNumberSuffix('Series #issue')).toBe('Series #issue')
    expect(stripIssueNumberSuffix('Series #a')).toBe('Series #a')
  })

  it('handles multi-part series names', () => {
    expect(stripIssueNumberSuffix('The Amazing Spider-Man #135')).toBe('The Amazing Spider-Man')
    expect(stripIssueNumberSuffix('Universe X #142')).toBe('Universe X')
    expect(stripIssueNumberSuffix('Marvels Project #337')).toBe('Marvels Project')
  })
})