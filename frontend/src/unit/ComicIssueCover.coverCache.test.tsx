import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ComicIssueCover } from '../components/ComicIssueCard'
import { queryKeys } from '../query/queryKeys'
import { queryClient } from '../query/queryClient'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

beforeEach(() => {
  transport = installReadingListTransport({})
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

it('records a loaded cover under its issue id for cache-only reuse (#6111)', () => {
  render(
    <ComicIssueCover
      issueId={75}
      coverImageUrl="https://comicvine.gamespot.com/a/uploads/scale_medium/cover.jpg"
      threadTitle="Cable"
      issueNumber="75"
    />,
  )
  fireEvent.load(screen.getByRole('img'))
  expect(queryClient.getQueryData(queryKeys.covers.issue(75))).toBe(
    'https://comicvine.gamespot.com/a/uploads/scale_medium/cover.jpg',
  )
})
