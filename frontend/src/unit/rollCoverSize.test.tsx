import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { ComicIssueCover } from '../components/ComicIssueCard'
import { ComicCoverViewer } from '../pages/RollPage/components/ComicCoverViewer'
import { RateCoverBackdrop } from '../pages/RollPage/components/RateCoverBackdrop'
import { RollCover } from '../pages/RollPage/components/RollCover'
import { coverUrlForSettledFace } from '../pages/RollPage/rateTransition'
import { ROLL_COVER_SIZE, coverUrlForDisplay } from '../utils/coverImageSource'

const STORED = 'https://comicvine.gamespot.com/a/uploads/scale_small/11/8407/cover.jpg'
const variant = (name: string) => STORED.replace('scale_small', name)

function image() {
  return screen.getByRole<HTMLImageElement>('img')
}

describe('one cover size across Roll, die and rating (#8407)', () => {
  it('asks for the die rendition on a small Roll cover', () => {
    const die = coverUrlForSettledFace([{ face: 1, issueId: 10, coverUrl: STORED }], 1)
    expect(die).toBe(variant('scale_large'))

    render(
      <RollCover
        thread={{ id: 1, title: 'Saga', issue_id: 10, issue_number: '4' }}
        face={1}
        card={{
          issue_id: 10,
          thread_id: 1,
          thread_title: 'Saga',
          issue_number: '4',
          status: 'unread',
          mapping_state: 'confirmed',
          has_confirmed_identity: true,
          cover_image_url: STORED,
        }}
        onOpen={vi.fn()}
      />,
    )

    expect(image()).toHaveAttribute('src', die)
    expect(coverUrlForDisplay(STORED, ROLL_COVER_SIZE)).toBe(die)
  })

  it('retries a Roll cover at medium, then reports it missing once', () => {
    const onImageError = vi.fn()
    render(
      <ComicIssueCover
        coverImageUrl={STORED}
        threadTitle="Saga"
        issueNumber="4"
        displaySize={ROLL_COVER_SIZE}
        onImageError={onImageError}
      />,
    )

    fireEvent.error(image())
    expect(image()).toHaveAttribute('src', variant('scale_medium'))
    expect(onImageError).not.toHaveBeenCalled()

    fireEvent.error(image())
    expect(screen.getByLabelText('No cover for Saga #4')).toBeInTheDocument()
    expect(onImageError).toHaveBeenCalledTimes(1)
  })

  it('retries the Rate backdrop at medium when the large rendition is missing', () => {
    render(
      <RateCoverBackdrop
        originalUrl={variant('scale_large')}
        fallbackUrl={variant('scale_medium')}
        warmUrl={null}
        originalReady={false}
        showSpinner={false}
        transitionDurationMs={0}
        onOriginalLoad={vi.fn()}
      />,
    )
    const backdrop = () => document.querySelector('.roll-rate-art-image img')

    fireEvent.error(backdrop()!)

    expect(backdrop()).toHaveAttribute('src', variant('scale_medium'))
  })

  it('asks for the original only in the full-screen viewer, with the stored URL as backup', () => {
    render(<ComicCoverViewer isOpen onClose={vi.fn()} imageUrl={STORED} alt="Saga 4" />)
    expect(image()).toHaveAttribute('src', variant('original'))

    fireEvent.error(image())

    expect(image()).toHaveAttribute('src', STORED)
  })
})
