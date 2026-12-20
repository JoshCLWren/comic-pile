import { act, render, screen } from '../test/renderWithQueryClient'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { CoverFlight, type CoverFlightState } from '../pages/RollPage/components/CoverFlight'

const workspaceRect: DOMRect = {
  x: 100,
  y: 50,
  width: 900,
  height: 600,
  top: 50,
  left: 100,
  right: 1000,
  bottom: 650,
  toJSON: () => ({}),
}

const flight: CoverFlightState = {
  url: 'https://cdn.example.com/cover.jpg',
  rect: { left: 140, top: 90, width: 100, height: 150 },
}

type Keyframes = Record<string, string | number>[]

function installAnimate(finished: Promise<void>, onKeyframes: (frames: Keyframes) => void) {
  const previous = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'animate')
  Object.defineProperty(HTMLElement.prototype, 'animate', {
    configurable: true,
    writable: true,
    value: (frames: Keyframes) => {
      onKeyframes(frames)
      return { finished, cancel: vi.fn() }
    },
  })
  return () => {
    if (previous) Object.defineProperty(HTMLElement.prototype, 'animate', previous)
    else Reflect.deleteProperty(HTMLElement.prototype, 'animate')
  }
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('CoverFlight directional transition (#6031)', () => {
  it('finishes without animating when the explicit target has no width', () => {
    const frames = vi.fn()
    const restore = installAnimate(new Promise<void>(() => undefined), frames)
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(workspaceRect)
    try {
      const onDone = vi.fn()
      render(
        <CoverFlight
          flight={{ ...flight, targetRect: { left: 0, top: 0, width: 0, height: 0 } }}
          onDone={onDone}
        />,
      )
      expect(onDone).toHaveBeenCalledTimes(1)
      expect(frames).not.toHaveBeenCalled()
    } finally {
      restore()
    }
  })

  it('expands forward from the face rectangle in workspace space', async () => {
    let captured: Keyframes = []
    const restore = installAnimate(new Promise<void>(() => undefined), (f) => {
      captured = f
    })
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(workspaceRect)
    try {
      render(<CoverFlight flight={flight} onDone={vi.fn()} />)
      expect(screen.getByTestId('roll-cover-flight')).toHaveAttribute('data-direction', 'forward')
      expect(captured[0]).toMatchObject({ left: '40px', top: '40px', width: '100px', height: '150px' })
      expect(captured[1]).toMatchObject({ left: '0px', top: '0px', width: '900px', height: '600px', opacity: 0 })
    } finally {
      restore()
    }
  })

  it('resolves the destination at animation time when none was captured', () => {
    let captured: Keyframes = []
    const restore = installAnimate(new Promise<void>(() => undefined), (f) => {
      captured = f
    })
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(workspaceRect)
    try {
      render(
        <CoverFlight
          flight={flight}
          resolveTarget={() => ({ left: 300, top: 250, width: 80, height: 120 })}
          onDone={vi.fn()}
        />,
      )
      expect(captured[1]).toMatchObject({
        left: '200px',
        top: '200px',
        width: '80px',
        height: '120px',
      })
    } finally {
      restore()
    }
  })

  it('reverses toward an explicit target rectangle and fades out', async () => {
    let captured: Keyframes = []
    let resolveFinished: (() => void) | null = null
    const finished = new Promise<void>((resolve) => {
      resolveFinished = resolve
    })
    const restore = installAnimate(finished, (f) => {
      captured = f
    })
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(workspaceRect)
    try {
      const onDone = vi.fn()
      render(
        <CoverFlight
          direction="reverse"
          flight={{ ...flight, targetRect: { left: 300, top: 250, width: 80, height: 120 } }}
          onDone={onDone}
        />,
      )
      expect(screen.getByTestId('roll-cover-flight')).toHaveAttribute('data-direction', 'reverse')
      expect(captured[1]).toMatchObject({ left: '200px', top: '200px', width: '80px', height: '120px', opacity: 0 })
      await act(async () => {
        resolveFinished?.()
      })
      expect(onDone).toHaveBeenCalledTimes(1)
    } finally {
      restore()
    }
  })
})
