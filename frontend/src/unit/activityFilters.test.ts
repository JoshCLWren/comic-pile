/** Issue #3575: canonical History filter state shared by the query key and request. */
import { describe, expect, it } from 'vitest'
import {
  EMPTY_ACTIVITY_FILTERS,
  hasActiveActivityFilters,
  isInvertedDateRange,
  normalizeActivityFilters,
} from '../utils/activityFilters'
import { ACTIVITY_TYPE_OPTIONS, isActivityType } from '../utils/activityLabels'

describe('History filter normalization (#3575)', () => {
  it('trims text and lower-cases the type so equivalent inputs share a query key', () => {
    expect(
      normalizeActivityFilters({
        q: '  Saga  ',
        series: ' Paper Girls ',
        type: ' RATE ',
        dateFrom: ' 2026-11-08 ',
        dateTo: '2026-11-09',
      }),
    ).toEqual({
      q: 'Saga',
      series: 'Paper Girls',
      type: 'rate',
      dateFrom: '2026-11-08',
      dateTo: '2026-11-09',
    })
    expect(normalizeActivityFilters()).toEqual(EMPTY_ACTIVITY_FILTERS)
  })

  it('detects inverted ranges and active filters independently', () => {
    expect(
      isInvertedDateRange({ ...EMPTY_ACTIVITY_FILTERS, dateFrom: '2026-11-10', dateTo: '2026-11-09' }),
    ).toBe(true)
    expect(
      isInvertedDateRange({ ...EMPTY_ACTIVITY_FILTERS, dateFrom: '2026-11-09', dateTo: '2026-11-10' }),
    ).toBe(false)
    expect(
      isInvertedDateRange({ ...EMPTY_ACTIVITY_FILTERS, dateFrom: '2026-11-10', dateTo: '' }),
    ).toBe(false)
    expect(hasActiveActivityFilters(EMPTY_ACTIVITY_FILTERS)).toBe(false)
    expect(hasActiveActivityFilters({ ...EMPTY_ACTIVITY_FILTERS, type: '  ' })).toBe(false)
    expect(hasActiveActivityFilters({ ...EMPTY_ACTIVITY_FILTERS, q: ' Saga ' })).toBe(true)
  })

  it('only accepts reader-visible types published by the native contract', () => {
    for (const type of ACTIVITY_TYPE_OPTIONS) {
      expect(isActivityType(type)).toBe(true)
    }
    expect(isActivityType('read')).toBe(false)
    expect(isActivityType('not_a_type')).toBe(false)
  })
})
