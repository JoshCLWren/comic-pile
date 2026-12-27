import { act, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import Dice3D from './testUtils/headlessDie'
import type { DiceFaceArt, DiceSide } from '../components/diceTypes'
import { coverUrlForDisplay, isCoverImageWarm, resetCoverImageCacheForTests } from '../utils/coverImageSource'
import { cast } from '../utils/cast'
import { artSheetSize } from '../components/diceArtLayer'
import { applyMatrix3d } from './diceArtTestHelpers'
import { registerDice3DSettledArtRegression } from './testUtils/dice3dSettledArtRegression'

/**
 * Cover art on the die is a DOM layer of plain <img> elements projected with
 * CSS matrix3d (#6104). three.js is real here (real geometry, matrices and
 * camera); only the WebGL renderer is faked, so every projection is the real
 * one and no cover pixels are ever read.
 */

registerDice3DSettledArtRegression()

const frameCallbacks: FrameRequestCallback[] = []
const drawnText: string[] = []
const drawImage = vi.fn()
/** Record every `src` assignment so a test can prove no per-frame re-request. */
const imageSrcAssigns: string[] = []
const originalImageSrc = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, 'src')!
// The motion loop advances by frame-timestamp deltas, so frames must arrive on a
// monotonic clock like a real requestAnimationFrame (a constant 0 never moves the die).
let frameClockMs = 0

function stepFrames(count = 1): void {
  for (let i = 0; i < count; i++) {
    const pending = frameCallbacks.splice(0)
    frameClockMs += 16
    act(() => {
      for (const callback of pending) callback(frameClockMs)
    })
  }
}

beforeEach(() => {
  frameCallbacks.length = 0
  frameClockMs = 0
  drawnText.length = 0
  drawImage.mockClear()
  resetCoverImageCacheForTests()
  imageSrcAssigns.length = 0
  Object.defineProperty(HTMLImageElement.prototype, 'src', {
    configurable: true,
    get() { return originalImageSrc.get?.call(this) ?? '' },
    set(value: string) {
      imageSrcAssigns.push(value)
      originalImageSrc.set?.call(this, value)
    },
  })
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => frameCallbacks.push(callback))
  vi.stubGlobal('cancelAnimationFrame', vi.fn())
  // SAFETY: partial 2D context stub covers only the calls the atlas painter makes.
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(cast<CanvasRenderingContext2D>({
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 0,
    font: '',
    textAlign: 'left',
    textBaseline: 'top',
    fillRect: vi.fn(),
    strokeRect: vi.fn(),
    fillText: vi.fn((text: string) => { drawnText.push(text) }),
    drawImage,
  }))
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  Object.defineProperty(HTMLImageElement.prototype, 'src', originalImageSrc)
})

const PER_FACE_DICE: DiceSide[] = [2, 4, 6, 8, 10, 12, 20, 30]

const cover = (face: number, sides: number) =>
  `https://comicvine.gamespot.com/a/uploads/scale_large/1/${sides}/${face}-cover.jpg`

/** Fixture issue ids offset into a distinct range from face numbers. */
const FIXTURE_ISSUE_ID_OFFSET = 100

function fullArt(sides: number): DiceFaceArt[] {
  return Array.from({ length: sides }, (_, index) => ({
    face: index + 1,
    issueId: index + FIXTURE_ISSUE_ID_OFFSET,
    threadId: index + 1,
    coverUrl: cover(index + 1, sides),
    identityLabel: `Issue ${index + 1}`,
  }))
}

function artImages(container: HTMLElement): HTMLImageElement[] {
  return Array.from(container.querySelectorAll<HTMLImageElement>('.dice-art-layer img[data-die-face]'))
}

function visibleImages(container: HTMLElement): HTMLImageElement[] {
  return artImages(container).filter((image) => image.style.visibility === 'visible')
}

describe('DOM-projected die cover art', () => {
  it.each(PER_FACE_DICE)(
    'gives every covered face of a d%i an <img> with the exact display URL and a matrix3d transform',
    (sides) => {
      const { container } = render(<Dice3D sides={sides} value={1} lockMotion faceArt={fullArt(sides)} />)
      stepFrames(2)

      const images = artImages(container)
      expect(images).toHaveLength(sides)
      for (const image of images) {
        const face = Number(image.dataset.dieFace)
        expect(image.getAttribute('src')).toBe(coverUrlForDisplay(cover(face, sides), 'hero'))
        expect(image.getAttribute('crossorigin')).toBeNull()
        // jsdom does not reflect the fetchPriority IDL to an attribute; the
        // property the layer sets is the contract browsers honor.
        if (face === 1) expect(image.fetchPriority).toBe('high')
        else expect(image.fetchPriority).not.toBe('high')
      }
      const visible = visibleImages(container)
      expect(visible.length).toBeGreaterThan(0)
      for (const image of visible) expect(image.style.transform).toMatch(/^matrix3d\(/)
      // The settled winner is always facing the camera.
      expect(visible.map((image) => image.dataset.dieFace)).toContain('1')
    },
  )

  it.each(PER_FACE_DICE)(
    'projects the winning d%i cover unmirrored, in the same orientation as its numeral',
    (sides) => {
      const { container } = render(<Dice3D sides={sides} value={1} lockMotion faceArt={fullArt(sides)} />)
      stepFrames(2)
      const winner = visibleImages(container).find((image) => image.dataset.dieFace === '1')
      const matrix = winner?.style.transform ?? ''
      const width = Number.parseFloat(winner?.style.width ?? '')
      const height = Number.parseFloat(winner?.style.height ?? '')
      const [tl, tr, , bl] = [[0, 0], [width, 0], [width, height], [0, height]].map(([x, y]) =>
        applyMatrix3d(matrix, x, y),
      )
      // Screen y points down, so a positive cross product is a non-mirrored mapping.
      const cross = (tr[0] - tl[0]) * (bl[1] - tl[1]) - (tr[1] - tl[1]) * (bl[0] - tl[0])
      expect(cross).toBeGreaterThan(0)
    },
  )

  it.each([600, 900])(
    'keeps the d10 hero raster large enough at a %ipx stage without enlarging the projected face (#7087)',
    (stagePx) => {
      vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(stagePx)
      vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(stagePx)
      const { container } = render(<Dice3D sides={10} value={1} lockMotion faceArt={fullArt(10)} />)
      stepFrames(2)
      const image = visibleImages(container).find((entry) => entry.dataset.dieFace === '1')
      if (!image) throw new Error('Missing d10 winner')
      const width = Number.parseFloat(image.style.width)
      const height = Number.parseFloat(image.style.height)
      // Firefox composites the clipped image before applying the CSS transform.
      const points = [[0, 0], [width, 0], [width, height], [0, height]].map(([x, y]) =>
        applyMatrix3d(image.style.transform, x, y),
      )
      const extent = (axis: number) => {
        const values = points.map((point) => point[axis])
        return Math.max(...values) - Math.min(...values)
      }
      if (stagePx === 600) {
        expect(Math.round(extent(0))).toBe(224)
        expect(Math.round(extent(1))).toBe(230)
      }
      expect(width).toBeGreaterThanOrEqual(extent(0))
      expect(height).toBeGreaterThanOrEqual(extent(1))
    },
  )

  it('keeps a settled d6 face raster-covering its projection at the maximum hero stage (#7087)', () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(900)
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(900)
    const { container } = render(<Dice3D sides={6} value={1} lockMotion faceArt={fullArt(6)} />)
    stepFrames(2)
    const image = visibleImages(container).find((entry) => entry.dataset.dieFace === '1')
    if (!image) throw new Error('Missing d6 winner')
    const width = Number.parseFloat(image.style.width)
    const height = Number.parseFloat(image.style.height)
    const points = [[0, 0], [width, 0], [width, height], [0, height]].map(([x, y]) =>
      applyMatrix3d(image.style.transform, x, y),
    )
    const extent = (axis: number) => {
      const values = points.map((point) => point[axis])
      return Math.max(...values) - Math.min(...values)
    }
    // The settled d6 face fills the hero stage, so its projection must stay
    // above the retired 512px basis — a 512 raster would visibly soften here.
    expect(extent(0)).toBeGreaterThan(512)
    expect(width).toBeGreaterThanOrEqual(extent(0))
    expect(height).toBeGreaterThanOrEqual(extent(1))
  })

  it('records loaded hero covers in the shared session cache without per-frame re-requests (#7087)', () => {
    const { container } = render(<Dice3D sides={6} value={1} lockMotion faceArt={fullArt(6)} />)
    stepFrames(2)
    const winner = visibleImages(container).find((image) => image.dataset.dieFace === '1')
    if (!winner) throw new Error('Missing d6 winner')
    const heroSrc = coverUrlForDisplay(cover(1, 6), 'hero') ?? cover(1, 6)
    expect(heroSrc).toContain('/scale_large/')
    Object.defineProperty(winner, 'complete', { configurable: true, value: true })
    Object.defineProperty(winner, 'naturalWidth', { configurable: true, value: 400 })

    act(() => { winner.dispatchEvent(new Event('load')) })
    expect(isCoverImageWarm(heroSrc)).toBe(true)

    // Re-projection must never reassign the source: transforms change, src does not.
    const assigned = winner.getAttribute('src')
    imageSrcAssigns.length = 0
    stepFrames(3)
    expect(imageSrcAssigns).toHaveLength(0)
    expect(winner.getAttribute('src')).toBe(assigned)
  })

  it('shows only the winning face of a d6 when the die is settled', () => {
    const { container } = render(<Dice3D sides={6} value={3} lockMotion faceArt={fullArt(6)} />)
    stepFrames(2)
    expect(visibleImages(container).map((image) => image.dataset.dieFace)).toEqual(['3'])
  })

  it('shows art on the winning face only for d50 and d100', () => {
    for (const sides of [50, 100] as const) {
      const { container, unmount } = render(
        <Dice3D sides={sides} value={7} lockMotion faceArt={fullArt(sides)} />,
      )
      stepFrames(2)
      expect(artImages(container)).toHaveLength(sides)
      expect(visibleImages(container).map((image) => image.dataset.dieFace)).toEqual(['7'])
      unmount()
    }
  })

  it('keeps numeric labels for faces without cover art and under faces with art', () => {
    const art: DiceFaceArt[] = [
      { face: 1, issueId: 1, coverUrl: cover(1, 4) },
      { face: 2, issueId: 2, coverUrl: null },
      { face: 3, issueId: 3, coverUrl: cover(3, 4) },
    ]
    const { container } = render(<Dice3D sides={4} value={2} lockMotion faceArt={art} />)
    stepFrames(2)

    expect(artImages(container).map((image) => image.dataset.dieFace).sort()).toEqual(['1', '3'])
    expect(drawnText).toEqual(expect.arrayContaining(['1', '2', '3']))
    // Face 2 has no cover: the numeral is all that is on it.
    expect(visibleImages(container)).toHaveLength(0)
  })

  it('retries the same winning ComicVine issue once at medium when large fails', () => {
    const { container } = render(<Dice3D sides={10} value={2} lockMotion faceArt={fullArt(10)} />)
    stepFrames(2)
    const winner = artImages(container).find((img) => img.dataset.dieFace === '2')
    if (!winner) throw new Error('Missing face 2 cover')
    expect(artImages(container).filter((img) => img.fetchPriority === 'high')).toEqual([winner])
    expect(winner.src).toBe(cover(2, 10))
    act(() => { winner.dispatchEvent(new Event('error')) })
    expect(winner.src).toBe(coverUrlForDisplay(cover(2, 10), 'featured'))
    expect(winner.dataset.state).toBe('loading')
    act(() => { winner.dispatchEvent(new Event('load')) })
    stepFrames(8)
    expect(winner.dataset.state).toBe('loaded')
    expect(visibleImages(container)).toContain(winner)
    const count = imageSrcAssigns.filter((src) => src === winner.src).length
    expect(count).toBe(1)
  })

  it('falls back to the numeral when a cover image fails to load', () => {
    const { container } = render(<Dice3D sides={6} value={1} lockMotion faceArt={fullArt(6)} />)
    stepFrames(2)
    const winner = visibleImages(container)[0]
    expect(winner).toBeDefined()

    act(() => {
      winner.dispatchEvent(new Event('error'))
      winner.dispatchEvent(new Event('error'))
    })
    stepFrames(1)

    expect(container.contains(winner)).toBe(false)
    expect(artImages(container)).toHaveLength(5)
    expect(drawnText).toContain('1')
  })

  it('keeps every face to one layer and all of them within a phone memory limit (#7932)', () => {
    const { container } = render(<Dice3D sides={20} value={1} lockMotion faceArt={fullArt(20)} />)
    stepFrames(2)
    const layer = container.querySelector('.dice-art-layer')
    expect(layer?.children).toHaveLength(20)
    // Graphics memory of the cover sheets on a 390px phone at 3x, 4 bytes a pixel.
    for (const sides of [2, 4, 6, 8, 10, 12, 20]) {
      const side = artSheetSize(340, sides) * 3
      const layers = sides === 4 ? 12 : sides // each side of the bar has two points
      expect((layers * side * side * 4) / 1024 / 1024, `d${sides} MB`).toBeLessThan(50)
    }
  })

  it('carries each cover of the four-sided bar onto its two points, mirrored at the edge (#7930)', () => {
    const { container } = render(<Dice3D sides={4} value={1} lockMotion faceArt={fullArt(4)} />)
    stepFrames(2)
    for (const face of [1, 2, 3, 4]) {
      const cover = container.querySelector<HTMLImageElement>(`img[data-die-face="${face}"]`)
      const ends = [...container.querySelectorAll<HTMLImageElement>(`img[data-die-mirror="${face}"]`)]
      expect(ends.map((image) => image.src)).toEqual([cover?.src, cover?.src])
      expect(ends.map((image) => image.style.objectPosition)).toEqual(['center top', 'center bottom'])
    }
    // The edge a point shares with its side shows the same place on the cover.
    const points = (image: HTMLImageElement | null, y: number) => {
      if (!image) throw new Error('Missing cover')
      const [width, height] = [image.style.width, image.style.height].map(Number.parseFloat)
      return applyMatrix3d(image.style.transform, width / 2, y * height)
    }
    const side = container.querySelector<HTMLImageElement>('img[data-die-face="1"]')
    const [top, bottom] = [...container.querySelectorAll<HTMLImageElement>('img[data-die-mirror="1"]')]
    for (const [point, edge] of [[top, 0], [bottom, 1]] as const) {
      const [near, far, shared] = [points(point, edge), points(point, 1 - edge), points(side, edge)]
      expect(Math.abs(near[1] - shared[1])).toBeLessThan(Math.abs(far[1] - shared[1]) / 4)
    }
  })

  it('sizes a cover sheet to the die that is shown (#7932)', () => {
    expect(artSheetSize(340, 20)).toBeLessThan(300) // phone d20
    expect(artSheetSize(900, 6)).toBe(1024) // largest hero d6
    expect(artSheetSize(100, 20)).toBe(160) // never soft
    expect(artSheetSize(0, 20)).toBe(1024) // stage not measured yet
  })

  it('shows a loading spinner instead of numeral faces until the art resolves', async () => {
    const { container } = render(<Dice3D sides={6} value={1} lockMotion faceArt={fullArt(6)} />)
    const root = container.querySelector('.dice-3d')
    expect(root).toHaveClass('dice-3d-loading')
    expect(screen.getByTestId('dice-art-loading')).toBeInTheDocument()

    const images = artImages(container)
    act(() => {
      images.forEach((image) => image.dispatchEvent(new Event('load')))
    })
    await waitFor(() => expect(root).not.toHaveClass('dice-3d-loading'))
    expect(screen.queryByTestId('dice-art-loading')).not.toBeInTheDocument()
    expect(root).toHaveAttribute('data-art-ready', 'true')
  })

  it('reveals the die with its numeral fallback when cover art fails', async () => {
    const { container } = render(<Dice3D sides={4} value={1} lockMotion faceArt={fullArt(4)} />)
    const root = container.querySelector('.dice-3d')
    expect(screen.getByTestId('dice-art-loading')).toBeInTheDocument()

    act(() => {
      container.querySelectorAll('.dice-art-layer img').forEach((image) => {
        image.dispatchEvent(new Event('error'))
        image.dispatchEvent(new Event('error'))
      })
    })
    await waitFor(() => expect(root).not.toHaveClass('dice-3d-loading'))
    expect(screen.queryByTestId('dice-art-loading')).not.toBeInTheDocument()
  })

  it('reports art ready once every cover image has loaded or failed', async () => {
    const { container } = render(<Dice3D sides={8} value={1} lockMotion faceArt={fullArt(8)} />)
    const root = container.querySelector('.dice-3d')
    expect(root).toHaveAttribute('data-art-ready', 'false')

    const images = artImages(container)
    act(() => {
      images.slice(0, 7).forEach((image) => image.dispatchEvent(new Event('load')))
      images[7].dispatchEvent(new Event('error'))
      images[7].dispatchEvent(new Event('error'))
    })
    await act(async () => { await Promise.resolve() })
    expect(root).toHaveAttribute('data-art-ready', 'true')
  })

  it('re-projects the art every frame while the die tumbles', () => {
    const { container } = render(<Dice3D sides={6} value={1} isRolling faceArt={fullArt(6)} />)
    stepFrames(1)
    const snapshot = () => visibleImages(container).map((image) => `${image.dataset.dieFace}:${image.style.transform}`)

    const first = snapshot()
    stepFrames(1)
    const second = snapshot()
    stepFrames(1)
    const third = snapshot()

    expect(first.length).toBeGreaterThan(0)
    expect(second).not.toEqual(first)
    expect(third).not.toEqual(second)
    for (const entry of [...first, ...second, ...third]) expect(entry).toMatch(/:matrix3d\(/)
  })

  it('rides the same optical-centring transform as the canvas', () => {
    const { container } = render(<Dice3D sides={6} value={1} lockMotion faceArt={fullArt(6)} />)
    stepFrames(3)
    const canvas = container.querySelector('canvas')
    const layer = container.querySelector<HTMLElement>('.dice-art-layer')
    expect(layer?.style.transform).toBe(canvas?.style.transform)
  })

  it('never requests an image proxy, fetches pixels or draws a cover to a canvas', () => {
    const fetchSpy = vi.fn()
    vi.stubGlobal('fetch', fetchSpy)
    const { container } = render(<Dice3D sides={4} value={1} faceArt={fullArt(4)} />)
    stepFrames(3)

    expect(fetchSpy).not.toHaveBeenCalled()
    expect(drawImage).not.toHaveBeenCalled()
    for (const image of artImages(container)) {
      expect(image.getAttribute('src')).not.toContain('/images/proxy')
      expect(image.src.startsWith('blob:')).toBe(false)
    }
  })

  it('re-maps cover art to the new solid on a warm d6 to d20 switch (#6965)', () => {
    const { container, rerender } = render(<Dice3D sides={6} value={6} lockMotion faceArt={fullArt(6)} />)
    stepFrames(2)
    expect(artImages(container)).toHaveLength(6)

    rerender(<Dice3D sides={20} value={7} lockMotion faceArt={fullArt(20)} />)
    stepFrames(2)

    const images = artImages(container)
    expect(images).toHaveLength(20)
    const faces = images.map((image) => Number(image.dataset.dieFace)).sort((a, b) => a - b)
    expect(faces).toEqual(Array.from({ length: 20 }, (_, index) => index + 1))
    // The new solid's winner (face 7) is settled toward the reader.
    expect(visibleImages(container).map((image) => image.dataset.dieFace)).toContain('7')
    const winner = images.find((image) => image.dataset.dieFace === '7')
    expect(winner?.getAttribute('src')).toBe(coverUrlForDisplay(cover(7, 20), 'hero'))
  })

  it('replaces the art when the covers change and clears it for the numeral renderer', () => {
    const { container, rerender } = render(<Dice3D sides={4} value={1} lockMotion faceArt={fullArt(4)} />)
    stepFrames(2)
    const before = artImages(container)
    expect(before).toHaveLength(4)

    const changed = fullArt(4).map((face) => ({ ...face, coverUrl: `${face.coverUrl}?v=2` }))
    rerender(<Dice3D sides={4} value={1} lockMotion faceArt={changed} />)
    stepFrames(2)
    const after = artImages(container)
    expect(after).toHaveLength(4)
    expect(after.every((image) => image.getAttribute('src')?.endsWith('?v=2'))).toBe(true)

    rerender(<Dice3D sides={4} value={1} lockMotion faceArt={null} />)
    expect(artImages(container)).toHaveLength(0)
  })
})

/**
 * Purposeful die-state lighting (#6454 audit): a face's brightness is a graded
 * response to how directly it faces the reader. It is the physical lighting of
 * the solid, not decorative glow, so it must stay bounded and face-dependent.
 */
describe('die face lighting follows the presented pose', () => {
  function brightnessOf(image: HTMLImageElement | undefined): number {
    if (!image) return Number.NaN
    return Number.parseFloat(image.style.filter.replace(/[^0-9.]/g, ''))
  }

  it('lights the settled winner to full brightness', () => {
    const { container } = render(<Dice3D sides={6} value={1} lockMotion faceArt={fullArt(6)} />)
    stepFrames(3)

    const winner = visibleImages(container).find((image) => image.dataset.dieFace === '1')
    expect(winner).toBeDefined()
    expect(brightnessOf(winner)).toBeCloseTo(1, 2)
  })

  it('dims faces as they turn away from the reader', () => {
    const { container } = render(<Dice3D sides={6} value={1} isRolling faceArt={fullArt(6)} />)
    for (let frame = 0; frame < 12; frame += 1) stepFrames(1)

    const visible = visibleImages(container)
    expect(visible.length).toBeGreaterThan(0)
    const values = visible.map(brightnessOf)
    for (const value of values) {
      expect(value).toBeGreaterThanOrEqual(0.55)
      expect(value).toBeLessThanOrEqual(1)
    }
    // A graded response: turned-away faces are dimmer than the presented one.
    expect(Math.max(...values) - Math.min(...values)).toBeGreaterThan(0)
  })
})
