import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { ComicIssueCover } from '../components/ComicIssueCard'

describe('shared cover artwork fitting', () => {
  it('contains default cover artwork by ratio while hosts can still request a crop', () => {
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
})
