import { describe, expect, it } from 'vitest'
import {
  nextIssueLabel,
  seriesMetadataParts,
} from '../pages/QueuePage/queueSeriesMetadata'

type Metadata = Parameters<typeof seriesMetadataParts>[0]

const identity: Metadata = {
  year: 2024,
  volume: 'Absolute Batman',
  publisher: 'DC Comics',
}

describe('queueSeriesMetadata publication projection', () => {
  it('shows a provider status and the next solicited issue after identity fields', () => {
    const parts = seriesMetadataParts({
      ...identity,
      publication: {
        status: 'ongoing',
        label: 'Ongoing',
        source: 'metron',
        year_end: null,
        next_issue: {
          issue_number: '26',
          store_date: '2027-01-13',
          foc_date: '2027-01-18',
        },
      },
    })
    expect(parts.map((part) => part.label)).toEqual([
      '2024',
      'Absolute Batman',
      'DC Comics',
      'Ongoing',
      'Next #26 on sale 2027-01-13',
    ])
  })

  it('labels the ComicVine fallback and never invents a next issue', () => {
    const parts = seriesMetadataParts({
      ...identity,
      publication: {
        status: 'probably_active',
        label: 'Probably active',
        source: 'comicvine_release_gap',
      },
    })
    expect(parts.map((part) => part.key)).toEqual([
      'year',
      'volume',
      'publisher',
      'publication',
    ])
    expect(parts.at(-1)?.label).toBe('Probably active')
  })

  it('uses FOC only when the on-sale day is unknown', () => {
    expect(
      nextIssueLabel({ issue_number: '27', store_date: null, foc_date: '2027-01-18' }),
    ).toBe('Next #27 · FOC 2027-01-18')
    expect(nextIssueLabel({ issue_number: '27' })).toBe('Next #27')
  })
})
