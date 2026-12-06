import { fireEvent, render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import { ComicIssueCover } from '../components/ComicIssueCard'
import { queryKeys } from '../query/queryKeys'
import { queryClient } from '../query/queryClient'

vi.mock('../components/ComicIssueMappingAction', () => ({ default: () => null }))

it('contains default cover artwork by ratio while hosts can still request a crop (#6329)', () => {
  const image = 'https://comicvine.gamespot.com/a/uploads/scale_small/cover.jpg'
  const { rerender } = render(
    <ComicIssueCover coverImageUrl={image} threadTitle="Hellboy" issueNumber="1" variant="compact" />,
  )
  // The shared default must never stretch artwork: a wide or tall cover is
  // letterboxed inside the 2:3 frame instead of filling both dimensions.
  expect(screen.getByRole('img', { name: 'Cover for Hellboy #1' })).toHaveClass('object-contain')
  expect(screen.getByTestId('comic-issue-cover')).toHaveStyle({ aspectRatio: '2 / 3' })

  rerender(
    <ComicIssueCover
      coverImageUrl={image}
      threadTitle="Hellboy"
      issueNumber="1"
      variant="compact"
      imageClassName="h-full w-full object-cover"
    />,
  )
  const cropped = screen.getByRole('img', { name: 'Cover for Hellboy #1' })
  expect(cropped).toHaveClass('object-cover')
  expect(cropped).not.toHaveClass('object-contain')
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
