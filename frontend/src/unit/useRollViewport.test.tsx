import { useCallback, useRef, useState } from 'react'
import { act, fireEvent, render } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useRollViewport } from '../pages/RollPage/useRollViewport'
import type { RatingExitIntent } from '../pages/RollPage/rateTransition'
import { beginRouteRestore } from '../scroll/scrollCoordinator'
import { cast } from '../utils/cast'

function Harness() {
  const [isRatingView, setIsRatingView] = useState(false)
  const [pulse, setPulse] = useState(0)
  const exitIntentRef = useRef<RatingExitIntent>('dismissed')
  const takeExitIntent = useCallback((): RatingExitIntent => {
    const intent = exitIntentRef.current
    exitIntentRef.current = 'dismissed'
    return intent
  }, [])
  const { mainDieRef, ratingViewTopRef } = useRollViewport({ isRatingView, takeExitIntent })
  const leave = (intent: RatingExitIntent) => {
    exitIntentRef.current = intent
    setIsRatingView(false)
  }
  return (
    <div>
      <button type="button" data-testid="die-anchor" ref={mainDieRef} />
      <div data-testid="rating-top-anchor" ref={ratingViewTopRef} />
      <button type="button" onClick={() => setIsRatingView((value) => !value)}>
        toggle rating
      </button>
      <button type="button" onClick={() => leave('committed')}>
        save rating
      </button>
      <button type="button" onClick={() => leave('dismissed')}>
        cancel rating
      </button>
      <button type="button" onClick={() => setPulse((value) => value + 1)}>
        pulse
      </button>
      <output data-testid="pulse">{pulse}</output>
    </div>
  )
}

describe('useRollViewport (issue #2286)', () => {
  let scrollIntoView: ReturnType<typeof vi.spyOn>

  beforeEach(() => {
    scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView').mockClear()
  })

  afterEach(() => {
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
  })

  it('anchors to the rating surface start when entering rating mode from a non-zero scroll offset', () => {
    // The reader previously scrolled the Roll page (retained offset) when the
    // roll completes; the anchor must move the viewport to the result start.
    const scrollY = vi.spyOn(window, 'scrollY', 'get').mockReturnValue(400)
    const { getByRole, getByTestId } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))

    expect(scrollIntoView).toHaveBeenCalledTimes(1)
    expect(scrollIntoView.mock.instances[0]).toBe(getByTestId('rating-top-anchor'))
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'smooth', block: 'start' })

    scrollY.mockRestore()
  })

  it('returns the viewport to the die instantly after a committed save (issue #7301)', () => {
    // Saving from a non-zero Rate scroll offset must land the die in position on
    // the first visible Roll frame; a smooth scroll would show a clipped stage
    // first (a corrective scroll). Reduced motion is not required for this.
    const { getByRole, getByTestId } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    scrollIntoView.mockClear()

    fireEvent.click(getByRole('button', { name: 'save rating' }))
    expect(scrollIntoView).toHaveBeenCalledTimes(1)
    expect(scrollIntoView.mock.instances[0]).toBe(getByTestId('die-anchor'))
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'auto', block: 'start' })
  })

  it('keeps the smooth die return when the rating view is dismissed (issue #7301)', () => {
    // Cancel and replacement are not saves: the playful smooth return stays,
    // and the committed-save intent of an earlier failed save is not reused.
    const { getByRole, getByTestId } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    fireEvent.click(getByRole('button', { name: 'save rating' }))
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    scrollIntoView.mockClear()

    fireEvent.click(getByRole('button', { name: 'cancel rating' }))
    expect(scrollIntoView).toHaveBeenCalledTimes(1)
    expect(scrollIntoView.mock.instances[0]).toBe(getByTestId('die-anchor'))
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'smooth', block: 'start' })
  })

  it('re-anchors to the result start on every fresh entry, including re-entry after cancelling', () => {
    const { getByRole, getByTestId } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))

    const ratingTopCalls = scrollIntoView.mock.instances.filter(
      (instance: Element) => instance === getByTestId('rating-top-anchor'),
    )
    expect(ratingTopCalls).toHaveLength(2)
  })

  it('does not issue a second corrective scroll when the Roll view re-renders after save (issue #7301)', () => {
    // A delayed post-save pool update re-renders Roll after the rating view has
    // already closed. The die was anchored on the exit frame; later renders must
    // not scroll again.
    const { getByRole, getByTestId } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    scrollIntoView.mockClear()

    fireEvent.click(getByRole('button', { name: 'save rating' }))
    expect(scrollIntoView).toHaveBeenCalledTimes(1)
    expect(scrollIntoView.mock.instances[0]).toBe(getByTestId('die-anchor'))
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'auto', block: 'start' })

    scrollIntoView.mockClear()
    fireEvent.click(getByRole('button', { name: 'pulse' }))
    fireEvent.click(getByRole('button', { name: 'pulse' }))
    expect(scrollIntoView).not.toHaveBeenCalled()
  })

  it('keeps the exit anchor instant under reduced motion (issue #7301)', () => {
    vi.stubGlobal(
      'matchMedia',
      vi.fn(() => cast<MediaQueryList>({ matches: true })),
    )
    const { getByRole, getByTestId } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    scrollIntoView.mockClear()

    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    expect(scrollIntoView).toHaveBeenCalledTimes(1)
    expect(scrollIntoView.mock.instances[0]).toBe(getByTestId('die-anchor'))
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'auto', block: 'start' })
  })

  it('is inert on mount so route-level scroll restoration is never overridden', () => {
    // A back/forward arrival or reload restores the saved position through the
    // route-level `useScrollRestoration`; at mount no in-place transition has
    // occurred, so the hook must not fight that restoration.
    const { getByRole, getByTestId } = render(<Harness />)
    expect(scrollIntoView).not.toHaveBeenCalled()

    // A genuine in-place rating entry that follows any arrival (including a
    // page reached via back/forward or reload with navType 'POP', which a fresh
    // roll then turns into a false->true transition) must still anchor to the
    // rating surface start. E2E coverage in issue-2286 drives that browser flow.
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    expect(scrollIntoView).toHaveBeenCalledTimes(1)
    expect(scrollIntoView.mock.instances[0]).toBe(getByTestId('rating-top-anchor'))
  })

  it('does not re-anchor when async reader-context data re-renders the rating view', () => {
    const { getByRole } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    scrollIntoView.mockClear()

    fireEvent.click(getByRole('button', { name: 'pulse' }))
    expect(scrollIntoView).not.toHaveBeenCalled()
  })

  it('keeps the standard anchor when reading-boundaries content was already present at entry', () => {
    const { getByRole, getByTestId } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'pulse' }))
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))

    expect(scrollIntoView).toHaveBeenCalledTimes(1)
    expect(scrollIntoView.mock.instances[0]).toBe(getByTestId('rating-top-anchor'))
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'smooth', block: 'start' })
  })

  it('does not snap when optional reading data arrives during a rating view', () => {
    const { getByRole } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    scrollIntoView.mockClear()

    fireEvent.click(getByRole('button', { name: 'pulse' }))
    expect(scrollIntoView).not.toHaveBeenCalled()
  })

  it('does not snap when optional reading data arrives while the die view is active', () => {
    const { getByRole } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'pulse' }))
    expect(scrollIntoView).not.toHaveBeenCalled()
  })

  it('does not snap repeatedly as optional content updates keep the region present', () => {
    const { getByRole } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    scrollIntoView.mockClear()

    fireEvent.click(getByRole('button', { name: 'pulse' }))
    fireEvent.click(getByRole('button', { name: 'pulse' }))
    fireEvent.click(getByRole('button', { name: 'pulse' }))
    expect(scrollIntoView).not.toHaveBeenCalled()
  })

  it('uses an instant anchor when the reader prefers reduced motion', () => {
    // SAFETY: Stubbing matchMedia for the reduced-motion test; the minimal MediaQueryList shape with matches is sufficient for the hook.
    vi.stubGlobal(
      'matchMedia',
      vi.fn(() => cast<MediaQueryList>({ matches: true })),
    )
    const { getByRole } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))

    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'auto', block: 'start' })
  })

  it('keeps the full transition pairing when the die and rating targets are present', () => {
    const { container } = render(<Harness />)
    expect(container.querySelector('[data-testid="die-anchor"]')).not.toBeNull()
    expect(container.querySelector('[data-testid="rating-top-anchor"]')).not.toBeNull()
  })

  it('defers the transition scroll while a route restore is settling, then applies it', () => {
    // Roll semantic scrolling is the narrow exception to route scroll
    // ownership (#2582): it must never race an actively settling restore, but
    // the intentional transition still lands once the restore ends.
    const endRestore = beginRouteRestore()
    const { getByRole, getByTestId } = render(<Harness />)
    fireEvent.click(getByRole('button', { name: 'toggle rating' }))
    expect(scrollIntoView).not.toHaveBeenCalled()

    act(() => {
      endRestore()
    })
    expect(scrollIntoView).toHaveBeenCalledTimes(1)
    expect(scrollIntoView.mock.instances[0]).toBe(getByTestId('rating-top-anchor'))
  })
})