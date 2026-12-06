import { fireEvent, render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import { ComicIssueCover } from '../components/ComicIssueCard'
import { queryKeys } from '../query/queryKeys'
import { queryClient } from '../query/queryClient'

vi.mock('../components/ComicIssueMappingAction', () => ({ default: () => null }))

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
