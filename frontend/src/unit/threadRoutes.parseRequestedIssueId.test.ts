import { describe, expect, it } from 'vitest'

import { parseRequestedIssueId } from '../utils/threadRoutes'

describe('parseRequestedIssueId', () => {
  it('reads a positive canonical issue id', () => {
    expect(parseRequestedIssueId('?issue=115')).toBe(115)
    expect(parseRequestedIssueId('?foo=1&issue=115&prerequisites=1')).toBe(115)
  })

  it('treats absent, empty, and malformed targets as plain thread navigation', () => {
    expect(parseRequestedIssueId('')).toBe(0)
    expect(parseRequestedIssueId('?issue=')).toBe(0)
    expect(parseRequestedIssueId('?issue=abc')).toBe(0)
    expect(parseRequestedIssueId('?issue=1.5')).toBe(0)
    expect(parseRequestedIssueId('?issue=-3')).toBe(0)
    expect(parseRequestedIssueId('?issue=0')).toBe(0)
  })
})
