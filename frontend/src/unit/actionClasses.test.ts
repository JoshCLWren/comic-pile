import { describe, expect, it } from 'vitest'
import {
  readerPrimaryActionClass,
  rollPrimaryActionClass,
  rollSecondaryActionClass,
} from '../pages/RollPage/actionClasses'

describe('roll action classes (#7546)', () => {
  it('uses one sentence-case primary button style', () => {
    expect(rollPrimaryActionClass).toBe(readerPrimaryActionClass)
    expect(rollPrimaryActionClass).toContain('bg-[var(--theme-primary-action)]')
    expect(rollPrimaryActionClass).not.toMatch(/\buppercase\b/)
    expect(rollPrimaryActionClass).not.toContain('tracking-')
  })

  it('keeps a quiet secondary button style', () => {
    expect(rollSecondaryActionClass).toContain('border-[var(--theme-border)]')
    expect(rollSecondaryActionClass).not.toMatch(/\buppercase\b/)
  })
})
