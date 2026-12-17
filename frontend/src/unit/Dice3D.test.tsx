import { act, render } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import * as THREE from 'three'
import Dice3D from '../components/Dice3D'
import { getFaceRotation, getProjectedCenterOffsetPx } from '../components/diceProjection'
import { SPIN_DURATION_MS, getSettledFaceRotation } from '../components/diceMotion'
import { mixRollLaunchSeed } from '../components/diceTypes'
import { DEFAULT_DICE_RENDER_CONFIG, getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import { cast } from '../utils/cast'

import { diceMock, installDice3DHarness } from './testUtils/dice3dHarness'
import { registerIdleClockRegression } from './testUtils/dice3dIdleClockRegression'

vi.mock('three', async () => (await import('./testUtils/dice3dHarness')).createThreeMock())

installDice3DHarness()

it('renders dice container', () => {
  render(<Dice3D sides={6} value={3} />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
})

it('builds each supported geometry and handles animation/value changes', () => {
  for (const sides of [2, 4, 6, 8, 10, 12, 20, 30, 50, 100] as const) {
    const { unmount } = render(
      <Dice3D sides={sides} value={sides > 1 ? sides - 1 : 1} isRolling showValue={false} color={0xffaa00} />,
    )
    expect(document.querySelector('.dice-3d')).toBeInTheDocument()
    unmount()
  }
  const { rerender } = render(<Dice3D sides={6} value={1} isRolling={false} />)
  rerender(<Dice3D sides={6} value={6} isRolling />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  expect(diceMock.geometryCounts.length).toBeGreaterThanOrEqual(10)
})

it('renders a distinct two-faced coin and lands on the correct face', () => {
  const { rerender, unmount } = render(<Dice3D sides={2} value={1} lockMotion />)
  // The coin uses a 64-segment circular face and beveled rim, never a d6.
  expect(diceMock.geometryCounts.at(-1)).toBeGreaterThan(100)
  expect(diceMock.lastMesh?.rotation.set).toHaveBeenLastCalledWith(0, 0, 0)

  rerender(<Dice3D sides={2} value={2} lockMotion />)
  expect(diceMock.lastMesh?.rotation.set).toHaveBeenLastCalledWith(Math.PI, 0, 0)

  // Stale result values from a previous, larger die cannot produce face 3.
  rerender(<Dice3D sides={2} value={3} lockMotion />)
  expect(diceMock.lastMesh?.rotation.set).toHaveBeenLastCalledWith(0, 0, 0)
  unmount()
})

it('paints the approved edge token into the atlas band and samples it on the d2 rim', () => {
  const config = getDiceRenderConfigForSides(2)
  type RecordedPaint = { color: string; x: number; y: number; width: number; height: number }
  const paints: RecordedPaint[] = []
  type RecordingContext = {
    fillStyle: string
    strokeStyle: string
    lineWidth: number
    font: string
    textAlign: string
    textBaseline: string
    fillRect: ReturnType<typeof vi.fn>
    strokeRect: ReturnType<typeof vi.fn>
    fillText: ReturnType<typeof vi.fn>
    drawImage: ReturnType<typeof vi.fn>
  }
  const context: RecordingContext = {
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 0,
    font: '',
    textAlign: 'left',
    textBaseline: 'top',
    fillRect: vi.fn((x: number, y: number, width: number, height: number) => {
      paints.push({ color: context.fillStyle, x, y, width, height })
    }),
    strokeRect: vi.fn(),
    fillText: vi.fn(),
    drawImage: vi.fn(),
  }
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(
    cast<CanvasRenderingContext2D>(context),
  )

  render(<Dice3D sides={2} value={1} lockMotion />)

  const cols = Math.ceil(Math.sqrt(2))
  const rows = Math.ceil(2 / cols)
  const canvasWidth = config.tileSize * cols
  const canvasHeight = config.tileSize * rows
  // CanvasTexture flips Y: geometry UV (u, v) samples atlas pixel (u*width, (1-v)*height).
  const colorAt = (u: number, v: number): string | undefined => {
    const x = u * canvasWidth
    const y = (1 - v) * canvasHeight
    let color: string | undefined
    for (const paint of paints) {
      if (x >= paint.x && x <= paint.x + paint.width && y >= paint.y && y <= paint.y + paint.height) {
        color = paint.color
      }
    }
    return color
  }
  const uv = diceMock.uvBuffers.at(-1)
  expect(uv).toBeDefined()
  const sampled = new Set<string>()
  for (let index = 0; index < (uv?.length ?? 0); index += 2) {
    const color = colorAt(uv?.[index] ?? 0, uv?.[index + 1] ?? 0)
    if (color) sampled.add(color)
  }

  expect(paints).toContainEqual({
    color: config.edgeColor,
    x: 0,
    y: 0,
    width: canvasWidth,
    height: canvasHeight,
  })
  expect(sampled.has(config.edgeColor), 'the d2 rim must sample the edge-coloured atlas margin').toBe(true)
  expect(sampled.has(config.backgroundColor), 'lit faces must still sample the face background').toBe(true)
})

it('falls back to a six-sided geometry for an unsupported side count', () => {
  const before = diceMock.geometryCounts.length
  // SAFETY: sides=7 is deliberately outside the supported set to exercise the geometry fallback branch.
  render(<Dice3D sides={7 as never} value={1} />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  expect(diceMock.geometryCounts.length).toBeGreaterThan(before)
})

it('applies the d10 auto-centering render option', () => {
  render(
    <Dice3D
      sides={10}
      value={5}
      renderConfig={{
        ...DEFAULT_DICE_RENDER_CONFIG,
        global: { ...DEFAULT_DICE_RENDER_CONFIG.global, d10AutoCenter: true },
      }}
    />,
  )
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
})

it('renders safely when WebGL initialization fails', () => {
  diceMock.failRenderer = true
  expect(() => render(<Dice3D sides={6} value={1} />)).not.toThrow()
  diceMock.failRenderer = false
})

it('handles non-indexed geometry and an empty projected bounding box', () => {
  diceMock.noIndex = true
  diceMock.emptyBox = true
  const { unmount } = render(<Dice3D sides={6} value={2} lockMotion />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  unmount()
  diceMock.noIndex = false
  diceMock.emptyBox = false
})

it('switches animation modes for rolling, frozen, and locked presentation', () => {
  const { rerender, unmount } = render(<Dice3D sides={6} value={2} isRolling />)
  rerender(<Dice3D sides={6} value={3} freeze />)
  rerender(<Dice3D sides={6} value={4} lockMotion />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  unmount()
})

it('runs rolling, locked, frozen, and idle animation branches', () => {
  let nextFrame: FrameRequestCallback | undefined
  vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
    nextFrame = callback
    return 1
  }))
  const onRollComplete = vi.fn()
  const { rerender, unmount } = render(
    <Dice3D sides={6} value={2} isRolling onRollComplete={onRollComplete} />,
  )
  nextFrame?.(0)
  expect(diceMock.lastMesh?.rotation.x).toBeGreaterThan(0)
  const rollingX = diceMock.lastMesh?.rotation.x
  expect(rollingX).toBeGreaterThan(0)
  rerender(<Dice3D sides={6} value={3} freeze onRollComplete={onRollComplete} />)
  for (let frame = 1; frame < 25; frame += 1) nextFrame?.(frame)
  // The frozen die eases onto value 3 and snaps exactly onto that face, so the
  // resumed tumble starts from the settled pose rather than the rolling one.
  expect(onRollComplete).toHaveBeenCalledTimes(1)
  expect(diceMock.lastMesh?.rotation.set).toHaveBeenCalled()
  rerender(<Dice3D sides={6} value={4} isRolling />)
  const resumedX = diceMock.lastMesh?.rotation.x ?? 0
  // RAF timestamps must advance beyond the last frozen frame (24ms).
  nextFrame?.(40)
  expect(diceMock.lastMesh?.rotation.x).toBeGreaterThan(resumedX)
  expect(diceMock.lastMesh?.rotation.y).toBeGreaterThan(0)
  rerender(<Dice3D sides={6} value={5} />)
  nextFrame?.(56)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  unmount()
  expect(diceMock.geometryDisposals).toBeGreaterThan(0)
  expect(diceMock.materialDisposals).toBeGreaterThan(0)
})

it('falls back cleanly when canvas or WebGL initialization is unavailable', () => {
  const context = vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null)
  expect(() => render(<Dice3D sides={6} value={1} />)).toThrow('Unable to create 2D canvas context')
  context.mockRestore()

  diceMock.failRenderer = true
  const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
  const { container } = render(<Dice3D sides={6} value={1} />)
  expect(container.querySelector('.dice-3d')).toBeInTheDocument()
  expect(errorSpy).toHaveBeenCalledWith('WebGL initialization failed:', expect.any(Error))
  errorSpy.mockRestore()
  diceMock.failRenderer = false
})

it('disposes dice materials that do not have a texture map', () => {
  diceMock.noMap = true
  const { unmount } = render(<Dice3D sides={6} value={1} />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  unmount()
  diceMock.noMap = false
})

it('cleans up meshes that have no geometry or material', () => {
  diceMock.noGeometry = true
  diceMock.noMaterial = true
  const { unmount } = render(<Dice3D sides={6} value={1} />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  unmount()
  diceMock.noGeometry = false
  diceMock.noMaterial = false
})

it('rebuilds and disposes the previous mesh when render inputs change', () => {
  const { rerender, unmount } = render(<Dice3D sides={6} value={1} color={0xffffff} />)
  rerender(<Dice3D sides={8} value={2} color={0xff0000} />)
  expect(diceMock.geometryDisposals).toBeGreaterThan(0)
  unmount()
})

it('returns safe projection and rotation fallbacks for malformed render state', () => {
  diceMock.throwBox = true
  // SAFETY: the projection util is called with intentionally empty mesh/camera stubs to exercise its error fallback.
  expect(getProjectedCenterOffsetPx({} as THREE.Mesh, {} as THREE.PerspectiveCamera, 200, 200)).toEqual({ x: 0, y: 0 })
  diceMock.throwBox = false
  expect(getFaceRotation(1, null)).toEqual({ x: 0, y: 0, z: 0 })
})

it('projects a populated box and resolves a known face normal', () => {
  const normal = new THREE.Vector3(0, 0, 1)
  expect(getFaceRotation(1, new Map([[1, normal]]))).toEqual({ x: 0, y: 0, z: 0 })
  // SAFETY: the populated-box projection path uses stub mesh/camera objects whose own properties are never read.
  expect(getProjectedCenterOffsetPx({} as THREE.Mesh, {} as THREE.PerspectiveCamera, 200, 100)).toEqual({ x: -0, y: 0 })
})

it('completes a settled face animation callback', () => {
  let nextFrame: FrameRequestCallback | undefined
  vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
    nextFrame = callback
    return 1
  }))
  const onRollComplete = vi.fn()
  const { rerender } = render(<Dice3D sides={6} value={1} onRollComplete={onRollComplete} />)
  rerender(<Dice3D sides={6} value={2} onRollComplete={onRollComplete} />)
  nextFrame?.(1)
  expect(onRollComplete).toHaveBeenCalled()
})

it('resizes the renderer when a hidden container becomes visible', () => {
  let resizeCallback: ResizeObserverCallback | undefined
  const observe = vi.fn()
  const disconnect = vi.fn()
  class ResizeObserverMock {
    constructor(callback: ResizeObserverCallback) {
      resizeCallback = callback
    }
    observe = observe
    disconnect = disconnect
    unobserve = vi.fn()
  }
  vi.stubGlobal('ResizeObserver', ResizeObserverMock)

  const { container, unmount } = render(<Dice3D sides={4} value={1} />)
  // SAFETY: Dice3D always mounts the .dice-3d container div, so the selector result is the expected element here.
  const dieContainer = container.querySelector('.dice-3d') as HTMLDivElement
  expect(observe).toHaveBeenCalledWith(dieContainer)

  // Mounted while hidden: zero-sized container must not resize the renderer.
  Object.defineProperty(dieContainer, 'clientWidth', { configurable: true, value: 0 })
  Object.defineProperty(dieContainer, 'clientHeight', { configurable: true, value: 0 })
  act(() => {
    // SAFETY: mocked ResizeObserver entry objects carry no fields; the callback only inspects the entry list length.
    resizeCallback?.([], {} as ResizeObserver)
  })
  expect(diceMock.setSizeCalls.at(-1)).toEqual([200, 200])

  // Revealed at a smaller size: the renderer must track the container instead
  // of staying at the mount-time fallback size.
  Object.defineProperty(dieContainer, 'clientWidth', { configurable: true, value: 40 })
  Object.defineProperty(dieContainer, 'clientHeight', { configurable: true, value: 40 })
  act(() => {
    // SAFETY: mocked ResizeObserver entry objects carry no fields; the callback only inspects the entry list length.
    resizeCallback?.([], {} as ResizeObserver)
  })
  expect(diceMock.setSizeCalls.at(-1)).toEqual([40, 40])

  // A repeat callback at the same size must be a no-op.
  const callsAfterFirstResize = diceMock.setSizeCalls.length
  act(() => {
    // SAFETY: mocked ResizeObserver entry objects carry no fields; the callback only inspects the entry list length.
    resizeCallback?.([], {} as ResizeObserver)
  })
  expect(diceMock.setSizeCalls).toHaveLength(callsAfterFirstResize)

  unmount()
  expect(disconnect).toHaveBeenCalled()
})

it('pins the GL viewport to the floored drawing buffer at a fractional DPR (#7129)', () => {
  const dpr = 1.0909090909090908
  Object.defineProperty(window, 'devicePixelRatio', { configurable: true, value: dpr })
  try {
    let resizeCallback: ResizeObserverCallback | undefined
    class ResizeObserverMock {
      constructor(callback: ResizeObserverCallback) { resizeCallback = callback }
      observe = vi.fn()
      disconnect = vi.fn()
      unobserve = vi.fn()
    }
    vi.stubGlobal('ResizeObserver', ResizeObserverMock)
    const { container, unmount } = render(<Dice3D sides={4} value={1} />)
    expect(diceMock.setViewportCalls.at(-1)).toEqual([0, 0, 218 / dpr, 218 / dpr])
    // SAFETY: Dice3D always mounts the .dice-3d container div, so the selector result is the expected element here.
    const el = container.querySelector('.dice-3d') as HTMLDivElement
    Object.defineProperty(el, 'clientWidth', { configurable: true, value: 350 })
    Object.defineProperty(el, 'clientHeight', { configurable: true, value: 480 })
    act(() => {
      // SAFETY: mocked ResizeObserver entry objects carry no fields; the callback only inspects the entry list length.
      resizeCallback?.([], {} as ResizeObserver)
    })
    expect(diceMock.setSizeCalls.at(-1)).toEqual([350, 480])
    expect(diceMock.setViewportCalls.at(-1)).toEqual([0, 0, 381 / dpr, 523 / dpr])
    expect(diceMock.setScissorCalls.at(-1)).toEqual([0, 0, 381 / dpr, 523 / dpr])
    unmount()
  } finally {
    Object.defineProperty(window, 'devicePixelRatio', { configurable: true, value: 1 })
  }
})

it('skips resize observation when ResizeObserver is unavailable', () => {
  vi.stubGlobal('ResizeObserver', undefined)

  const { unmount } = render(<Dice3D sides={4} value={1} />)

  unmount()
})

it('keeps exact identity in the fallback when WebGL is unavailable', () => {
  diceMock.failRenderer = true
  const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
  const { container } = render(
    <Dice3D
      sides={2}
      value={2}
      faceArt={[
        { face: 1, issueId: 0, threadId: 1, coverUrl: null },
        { face: 2, issueId: 101, threadId: 2, coverUrl: null, identityLabel: 'Fixture issue #101' },
      ]}
    />,
  )

  const fallback = container.querySelector('[data-testid="dice-3d-fallback"]')
  expect(fallback).toHaveAttribute('data-die-face', '2')
  expect(fallback).toHaveAttribute('data-issue-id', '101')
  expect(fallback).toHaveTextContent('Fixture issue #101')
  errorSpy.mockRestore()
  diceMock.failRenderer = false
})

it('switches to the exact-identity fallback when the WebGL context is lost', () => {
  const { container } = render(
    <Dice3D
      sides={6}
      value={3}
      faceArt={[
        {
          face: 3,
          issueId: 103,
          threadId: 3,
          coverUrl: 'https://covers.test/b1-context-loss.jpg',
          identityLabel: 'Fixture issue #103',
        },
      ]}
    />,
  )
  const canvas = container.querySelector('canvas')
  expect(canvas).not.toBeNull()

  act(() => {
    canvas?.dispatchEvent(new Event('webglcontextlost', { cancelable: true }))
  })

  const fallback = container.querySelector('[data-testid="dice-3d-fallback"]')
  expect(fallback).toHaveAttribute('data-die-face', '3')
  expect(fallback).toHaveAttribute('data-issue-id', '103')
  expect(fallback).toHaveTextContent('Fixture issue #103')
})

/** B3: renderer-side idle motion, hidden-page pause and reduced-motion settle. */
describe('Dice3D idle and authoritative spin lifecycle (#6046)', () => {
  function frameDriver() {
    let nextFrame: FrameRequestCallback | undefined
    vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
      nextFrame = callback
      return 1
    }))
    return {
      tick: (timestamp: number) => act(() => { nextFrame?.(timestamp) }),
    }
  }

  // One renderer frame: Dice3D's animate-loop delta fallback is 16ms.
  const FRAME_INTERVAL_MS = 16
  registerIdleClockRegression(frameDriver)
  it('rotates slowly on renderer time and pauses when the page is hidden', () => {
    const frames = frameDriver()
    const { unmount } = render(<Dice3D sides={6} value={1} />)
    const mesh = diceMock.lastMesh
    expect(mesh).not.toBeNull()
    const pose = () => ({ x: mesh?.rotation.x ?? 0, y: mesh?.rotation.y ?? 0, z: mesh?.rotation.z ?? 0 })
    const dist = (a: { x: number; y: number; z: number }, b: { x: number; y: number; z: number }) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z)

    // The first sample completes the initial face settle; idle rotation starts from that pose (#7233).
    frames.tick(1000)
    const base = pose()
    frames.tick(1016)
    const first = pose()
    const step = dist(first, base)
    expect(step).toBeGreaterThan(0)
    expect(step).toBeLessThan(0.08)
    frames.tick(1066)
    expect(dist(pose(), base)).toBeGreaterThan(step)

    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden')
    act(() => { document.dispatchEvent(new Event('visibilitychange')) })
    const hidden = pose()
    frames.tick(4000)
    expect(pose()).toEqual(hidden)

    visibility.mockReturnValue('visible')
    act(() => { document.dispatchEvent(new Event('visibilitychange')) })
    frames.tick(4050)
    expect(pose()).not.toEqual(hidden)
    unmount()
  })

  it('keeps reduced-motion and idle-paused dice still while staying on the same face', () => {
    const frames = frameDriver()
    const { rerender, unmount } = render(<Dice3D sides={20} value={7} />)
    const mesh = diceMock.lastMesh
    frames.tick(100)
    const settled = { x: mesh?.rotation.x, y: mesh?.rotation.y, z: mesh?.rotation.z }
    frames.tick(116)
    expect({ x: mesh?.rotation.x, y: mesh?.rotation.y, z: mesh?.rotation.z }).not.toEqual(settled)
    rerender(<Dice3D sides={20} value={7} reducedMotion />)
    const stillY = mesh?.rotation.y ?? 0
    frames.tick(200)
    expect(mesh?.rotation.y).toBe(stillY)
    rerender(<Dice3D sides={20} value={7} reducedMotion={false} idlePaused />)
    frames.tick(300)
    expect(mesh?.rotation.y).toBe(stillY)
    unmount()
  })

  it('accelerates, decelerates and settles on every real face of all seven solids', () => {
    for (const sides of [2, 4, 6, 8, 10, 12, 20] as const) {
      for (const face of [1, sides] as const) {
        const frames = frameDriver()
        const onSettled = vi.fn()
        const art = Array.from({ length: sides }, (_, index) => ({
          face: index + 1,
          issueId: index === 0 ? 0 : 1000 + index,
          threadId: 8000 + index,
          coverUrl: null,
          identityLabel: `Fixture ${sides}/${index + 1}`,
        }))
        const { container, rerender, unmount } = render(
          <Dice3D sides={sides} value={1} faceArt={art} isRolling onSettled={onSettled} />,
        )
        const token = sides * 10 + face
        rerender(
          <Dice3D
            sides={sides}
            value={1}
            faceArt={art}
            isRolling
            onSettled={onSettled}
            spin={{
              token,
              face,
              issueId: face === 1 ? 0 : 1000 + face - 1,
              threadId: 8000 + face - 1,
              identityLabel: `Fixture ${sides}/${face}`,
            }}
          />,
        )

        // The commanded face is only reached after a visible traversal.
        frames.tick(1000)
        frames.tick(1400)
        const mesh = diceMock.lastMesh
        expect(onSettled).not.toHaveBeenCalled()
        const midX = mesh?.rotation.x ?? 0
        const midY = mesh?.rotation.y ?? 0
        expect(Math.abs(midX) + Math.abs(midY)).toBeGreaterThan(0.4)

        // Advance on the renderer's own clock, frame by frame to one frame past the spin duration.
        for (let at = 1400 + FRAME_INTERVAL_MS; at <= 1000 + SPIN_DURATION_MS + FRAME_INTERVAL_MS; at += FRAME_INTERVAL_MS) frames.tick(at)
        expect(onSettled).toHaveBeenCalledTimes(1)
        expect(onSettled).toHaveBeenCalledWith(token, face)

        const root = container.querySelector('.dice-3d')
        expect(root).toHaveAttribute('data-settled-face', String(face))
        expect(root).toHaveAttribute('data-settled-issue-id', String(face === 1 ? 0 : 1000 + face - 1))
        expect(root).toHaveAttribute('data-settled-thread-id', String(8000 + face - 1))
        expect(root).toHaveAttribute('data-settled-label', `Fixture ${sides}/${face}`)
        expect(root).toHaveAttribute('data-motion', 'settled')

        const target = getSettledFaceRotation(face, sides, null)
        expect(mesh?.rotation.set).toHaveBeenCalledWith(target.x, target.y, target.z)
        // A settled winner is presented, never continuously spinning.
        const stillX = mesh?.rotation.x ?? 0
        const stillY = mesh?.rotation.y ?? 0
        frames.tick(6000)
        expect(mesh?.rotation.x).toBe(stillX)
        expect(mesh?.rotation.y).toBe(stillY)
        expect(onSettled).toHaveBeenCalledTimes(1)
        unmount()
      }
    }
  })

  it('reproduces the pointer-seeded throw and varies the path for the same winner (#7234)', () => {
    const run = (seed: number) => {
      const frames = frameDriver()
      const onSettled = vi.fn()
      const launch = { pointerX: 0.25, pointerY: 0.75, seed }
      const { container, rerender, unmount } = render(
        <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} />,
      )
      frames.tick(1000)
      frames.tick(1160)
      const tumblePose = container.querySelector('.dice-3d')?.getAttribute('data-die-rotation')
      rerender(
        <Dice3D
          sides={6}
          value={1}
          isRolling
          launch={launch}
          onSettled={onSettled}
          spin={{ token: 9, face: 3, issueId: 102, threadId: 902, identityLabel: 'Fixture 3' }}
        />,
      )
      frames.tick(1300)
      const landingPose = container.querySelector('.dice-3d')?.getAttribute('data-die-rotation')
      for (let at = 1300 + FRAME_INTERVAL_MS; at <= 1300 + SPIN_DURATION_MS + FRAME_INTERVAL_MS; at += FRAME_INTERVAL_MS) {
        frames.tick(at)
      }
      const root = container.querySelector('.dice-3d')
      expect(onSettled).toHaveBeenCalledExactlyOnceWith(9, 3)
      const settledFace = root?.getAttribute('data-settled-face')
      const settledRotation = root?.getAttribute('data-die-rotation')
      const target = getSettledFaceRotation(3, 6, null)
      expect(settledRotation).toBe(
        `${target.x.toFixed(4)},${target.y.toFixed(4)},${target.z.toFixed(4)}`,
      )
      unmount()
      return { tumblePose, landingPose, settledFace, settledRotation }
    }
    const seedA = mixRollLaunchSeed(0.2, 0.3, 101)
    const seedB = mixRollLaunchSeed(0.8, 0.4, 101)
    const seedC = mixRollLaunchSeed(0.2, 0.3, 202)
    const first = run(seedA)
    expect(run(seedA)).toEqual(first)
    const pointerVariant = run(seedB)
    const entropyVariant = run(seedC)
    expect(pointerVariant.tumblePose).not.toBe(first.tumblePose)
    expect(entropyVariant.tumblePose).not.toBe(first.tumblePose)
    expect(pointerVariant.settledFace).toBe('3')
    expect(entropyVariant.settledFace).toBe('3')
    expect(pointerVariant.settledRotation).toBe(first.settledRotation)
    expect(entropyVariant.settledRotation).toBe(first.settledRotation)
  })

  it('settles immediately for reduced motion and ignores a stale settle token', () => {
    const frames = frameDriver()
    const onSettled = vi.fn()
    const { rerender, unmount } = render(<Dice3D sides={2} value={1} reducedMotion />)
    rerender(
      <Dice3D
        sides={2}
        value={1}
        reducedMotion
        onSettled={onSettled}
        spin={{ token: 77, face: 2, issueId: 1002, threadId: 2 }}
      />,
    )
    frames.tick(1000)
    expect(onSettled).toHaveBeenCalledTimes(1)
    expect(onSettled).toHaveBeenCalledWith(77, 2)
    expect(diceMock.lastMesh?.rotation.x).toBeCloseTo(Math.PI, 6)

    rerender(
      <Dice3D
        sides={2}
        value={1}
        reducedMotion
        onSettled={onSettled}
        spin={{ token: 77, face: 1, issueId: 1001, threadId: 1 }}
      />,
    )
    frames.tick(2000)
    expect(onSettled).toHaveBeenCalledTimes(1)
    unmount()
  })

  it('resumes the idle showcase when the spin command clears after a settle', () => {
    const frames = frameDriver()
    const onSettled = vi.fn()
    const { container, rerender, unmount } = render(
      <Dice3D
        sides={6}
        value={1}
        isRolling
        onSettled={onSettled}
        spin={{ token: 91, face: 4, issueId: 4004, threadId: 9 }}
      />,
    )
    frames.tick(1000)
    frames.tick(1500)
    for (let at = 1500 + FRAME_INTERVAL_MS; at <= 1000 + SPIN_DURATION_MS + FRAME_INTERVAL_MS; at += FRAME_INTERVAL_MS) frames.tick(at)

    const root = container.querySelector('.dice-3d')
    expect(onSettled).toHaveBeenCalledWith(91, 4)
    expect(root).toHaveAttribute('data-motion', 'settled')
    expect(root).toHaveAttribute('data-settled-face', '4')

    // Cancelling the offer clears the spin; the die returns to its idle tour.
    rerender(<Dice3D sides={6} value={1} isRolling={false} onSettled={onSettled} spin={null} />)
    expect(root).toHaveAttribute('data-motion', 'idle')
    expect(root).not.toHaveAttribute('data-settled-face')

    const idleY = diceMock.lastMesh?.rotation.y ?? 0
    frames.tick(6000)
    expect(diceMock.lastMesh?.rotation.y).not.toBe(idleY)
    unmount()
  })

  it('flips an idle coin continuously on renderer time so both faces show', () => {
    const frames = frameDriver()
    const onPreviewFace = vi.fn()
    const art = [1, 2].map((face) => ({ face, issueId: face, coverUrl: null }))
    const { container, unmount } = render(<Dice3D sides={2} value={1} faceArt={art} onPreviewFace={onPreviewFace} />)
    const mesh = diceMock.lastMesh

    // The first frame completes the initial face settle; idle motion starts from that pose (#7233).
    frames.tick(1000)
    const baseX = mesh?.rotation.x ?? 0
    const baseY = mesh?.rotation.y ?? 0
    const baseZ = mesh?.rotation.z ?? 0
    frames.tick(1016)
    const first = (mesh?.rotation.x ?? 0) - baseX
    expect(first).toBeGreaterThan(0)
    expect(first).toBeLessThan(0.08)
    expect(mesh?.rotation.y).toBe(baseY)
    expect(mesh?.rotation.z).toBe(baseZ)
    expect(container.querySelector('.dice-3d')).toHaveAttribute('data-motion', 'idle')

    frames.tick(1066)
    const later = (mesh?.rotation.x ?? 0) - baseX
    expect(later).toBeGreaterThan(first)
    expect(later).toBeLessThan(0.3)
    unmount()
  })

  it('keeps the Roll coin flipping forward with cover art and a live caption (#7233)', () => {
    const frames = frameDriver()
    const onPreviewFace = vi.fn<(face: number | null) => void>()
    const art = [1, 2].map((face) => ({ face, issueId: face, coverUrl: null }))
    const { unmount } = render(
      <Dice3D sides={2} value={1} faceArt={art} onPreviewFace={onPreviewFace} />,
    )
    frames.tick(1000)
    const mesh = diceMock.lastMesh
    const start = mesh?.rotation.x ?? 0
    const seen = new Set<number>()
    let previous = 0
    for (let i = 1; i <= 240; i++) {
      frames.tick(1000 + i * 16)
      const delta = (mesh?.rotation.x ?? 0) - start
      // Continuous forward flip (no dwell/reversal) with bounded per-frame steps.
      expect(delta).toBeGreaterThanOrEqual(previous - 1e-6)
      expect(delta - previous).toBeLessThan(0.08)
      previous = delta
      const last = onPreviewFace.mock.calls.at(-1)?.[0]
      if (last != null) seen.add(last)
    }
    expect([...seen].sort()).toEqual([1, 2])
    unmount()
  })

  it('holds a locked die stable across animation frames', () => {
    const frames = frameDriver()
    const { container, unmount } = render(<Dice3D sides={2} value={2} lockMotion />)
    const mesh = diceMock.lastMesh
    const settleCalls = mesh?.rotation.set.mock.calls.length ?? 0

    frames.tick(1000)
    frames.tick(1016)
    expect(container.querySelector('.dice-3d')).toHaveAttribute('data-motion', 'settled')
    expect(mesh?.rotation.set).toHaveBeenCalledWith(Math.PI, 0, 0)
    expect(mesh?.rotation.set.mock.calls.length).toBe(settleCalls)
    unmount()
  })
})

/** #6046 owner follow-up: warm denomination switches must not teleport the die. */
describe('Dice3D warm denomination transition (#6046)', () => {
  function frameDriver() {
    let nextFrame: FrameRequestCallback | undefined
    vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
      nextFrame = callback
      return 1
    }))
    return {
      tick: (timestamp: number) => act(() => { nextFrame?.(timestamp) }),
    }
  }

  it('carries the presented pose into newly committed geometry and face mapping', () => {
    const frames = frameDriver()
    const { rerender, unmount } = render(<Dice3D sides={6} value={1} />)
    frames.tick(1000)
    const presented = diceMock.lastMesh
    if (presented == null) throw new Error('the mounted die must have a mesh')
    presented.rotation.x = 1.1
    presented.rotation.y = 0.6
    presented.rotation.z = -0.2

    rerender(<Dice3D sides={20} value={1} />)
    const rebuilt = diceMock.lastMesh
    expect(rebuilt).not.toBe(presented)
    expect(rebuilt?.rotation.set).toHaveBeenCalledWith(1.1, 0.6, -0.2)
    unmount()
  })

  it('eases the camera framing on a warm switch and settles on the new distance', () => {
    const frames = frameDriver()
    const { rerender, unmount } = render(<Dice3D sides={6} value={1} cameraDistance={4} />)
    frames.tick(1000)
    const camera = diceMock.lastCamera
    if (camera == null) throw new Error('the mounted die must have a camera')
    expect(camera.position.z).toBeCloseTo(4, 3)

    rerender(<Dice3D sides={20} value={1} cameraDistance={2.75} />)
    frames.tick(1016)
    const eased = camera.position.z
    expect(eased).toBeLessThan(4)
    expect(eased).toBeGreaterThan(2.75)
    for (let at = 1032; at <= 2200; at += 16) frames.tick(at)
    expect(camera.position.z).toBeCloseTo(2.75, 2)
    unmount()
  })

  it('snaps the camera framing to a new denomination under reduced motion', () => {
    const frames = frameDriver()
    const { rerender, unmount } = render(<Dice3D sides={6} value={1} cameraDistance={4} reducedMotion />)
    frames.tick(1000)
    const camera = diceMock.lastCamera
    if (camera == null) throw new Error('the mounted die must have a camera')

    // Reduced motion must not interpolate the framing: the new distance is
    // applied exactly, with no intermediate eased pose.
    rerender(<Dice3D sides={20} value={1} cameraDistance={2.75} reducedMotion />)
    frames.tick(1016)
    expect(camera.position.z).toBeCloseTo(2.75, 6)
    unmount()
  })

  function fixtureArt(sides: number) {
    return Array.from({ length: sides }, (_, index) => ({
      face: index + 1,
      issueId: 100 + index,
      threadId: 900 + index,
      coverUrl: null,
      identityLabel: `Fixture ${index + 1}`,
    }))
  }

  /** Distance between two XYZ Euler poses; these tests keep every pose near one branch, so no wrap-around. */
  function poseStep(a: { x: number; y: number; z: number }, b: { x: number; y: number; z: number }) {
    return Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z)
  }

  it('moves a showcasing die without a snap from a warm switch through the showcase handover (#6965)', () => {
    const frames = frameDriver()
    const onPreviewFace = vi.fn()
    const { container, rerender, unmount } = render(<Dice3D sides={6} value={4} faceArt={fixtureArt(6)} onPreviewFace={onPreviewFace} />)
    for (let at = 1000; at <= 3000; at += 16) frames.tick(at)
    const presented = diceMock.lastMesh
    if (presented == null) throw new Error('the mounted die must have a mesh')
    presented.rotation.x = 1.1
    presented.rotation.y = 0.6
    presented.rotation.z = -0.2

    // d20 with a winning face that is not the showcase's first face: the die
    // settles there from the carried pose, then hands over to the showcase.
    rerender(<Dice3D sides={20} value={7} faceArt={fixtureArt(20)} onPreviewFace={onPreviewFace} />)
    const rebuilt = diceMock.lastMesh
    if (rebuilt == null) throw new Error('the rebuilt die must have a mesh')
    expect(rebuilt).not.toBe(presented)
    let previous = { x: rebuilt.rotation.x, y: rebuilt.rotation.y, z: rebuilt.rotation.z }
    expect(Math.hypot(previous.x, previous.y, previous.z)).toBeGreaterThan(0.5)
    let largestStep = 0
    for (let at = 3016; at <= 7000; at += 16) {
      frames.tick(at)
      const now = { x: rebuilt.rotation.x, y: rebuilt.rotation.y, z: rebuilt.rotation.z }
      largestStep = Math.max(largestStep, poseStep(previous, now))
      previous = now
    }
    expect(container.querySelector('.dice-3d')).toHaveAttribute('data-motion', 'idle')
    expect(largestStep).toBeLessThan(0.35)
    unmount()
  })

  it('resumes idle rotation from the presented pose without snapping (#7233)', () => {
    const frames = frameDriver()
    const onPreviewFace = vi.fn()
    const props = { sides: 20 as const, value: 1, faceArt: fixtureArt(20), onPreviewFace }
    const { rerender, unmount } = render(<Dice3D {...props} idlePaused />)
    for (let at = 1000; at <= 2000; at += 16) frames.tick(at)
    const mesh = diceMock.lastMesh
    if (mesh == null) throw new Error('the mounted die must have a mesh')
    const presented = { x: 1.1, y: 0.6, z: -0.2 }
    mesh.rotation.x = presented.x
    mesh.rotation.y = presented.y
    mesh.rotation.z = presented.z

    rerender(<Dice3D {...props} />)
    frames.tick(2016)
    expect(poseStep(presented, mesh.rotation)).toBeLessThan(0.05)
    frames.tick(2032)
    const moved = poseStep(presented, mesh.rotation)
    expect(moved).toBeGreaterThan(0)
    expect(moved).toBeLessThan(0.2)
    unmount()
  })

  it('pause/resume preserves pose and reports the actual visible face (#7233)', () => {
    const frames = frameDriver()
    const onPreviewFace = vi.fn<(face: number | null) => void>()
    const props = { sides: 20 as const, value: 1, faceArt: fixtureArt(20), onPreviewFace }
    const { rerender, unmount } = render(<Dice3D {...props} />)
    for (let at = 1000; at <= 2208; at += 16) frames.tick(at)
    const mesh = diceMock.lastMesh
    if (mesh == null) throw new Error('the mounted die must have a mesh')
    const mid = { x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }

    rerender(<Dice3D {...props} idlePaused />)
    frames.tick(2224); frames.tick(3200)
    expect({ x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }).toEqual(mid)
    const callsDuringPause = onPreviewFace.mock.calls.length
    frames.tick(4200)
    expect(onPreviewFace.mock.calls.length).toBe(callsDuringPause)

    rerender(<Dice3D {...props} />)
    frames.tick(5016)
    expect(poseStep(mid, mesh.rotation)).toBeLessThan(0.05)
    frames.tick(5032)
    expect(poseStep(mid, mesh.rotation)).toBeGreaterThan(0)
    const last = onPreviewFace.mock.calls.at(-1)?.[0]
    expect(last).toBeGreaterThanOrEqual(1)
    expect(last).toBeLessThanOrEqual(20)
    unmount()
  })

  it('keeps the presented pose non-zero on the new solid when it switches (#6965)', () => {
    const frames = frameDriver()
    const { rerender, unmount } = render(<Dice3D sides={6} value={1} />)
    frames.tick(1000)
    const presented = diceMock.lastMesh
    if (presented == null) throw new Error('the mounted die must have a mesh')
    presented.rotation.x = 1.1
    presented.rotation.y = 0.6
    presented.rotation.z = -0.2

    rerender(<Dice3D sides={20} value={7} />)
    const rebuilt = diceMock.lastMesh
    if (rebuilt == null) throw new Error('the rebuilt die must have a mesh')
    expect(rebuilt).not.toBe(presented)
    // The rebuilt d20 starts from the carried pose, never the zero pose.
    expect(Math.hypot(rebuilt.rotation.x, rebuilt.rotation.y, rebuilt.rotation.z)).toBeGreaterThan(0.5)
    expect(rebuilt.rotation.set).toHaveBeenCalledWith(1.1, 0.6, -0.2)
    unmount()
  })

  it('re-targets a rolling die to the new denomination value instead of the old solid target (#6965)', () => {
    const frames = frameDriver()
    const onRollComplete = vi.fn()
    const { rerender, unmount } = render(<Dice3D sides={6} value={6} onRollComplete={onRollComplete} />)
    frames.tick(1000)
    rerender(<Dice3D sides={6} value={6} isRolling onRollComplete={onRollComplete} />)
    frames.tick(1016)

    // Mid-roll denomination switch: the rebuild clears the stale target, and
    // the value effect re-aims at face 7 of the new solid once rolling ends.
    rerender(<Dice3D sides={20} value={7} isRolling onRollComplete={onRollComplete} />)
    rerender(<Dice3D sides={20} value={7} onRollComplete={onRollComplete} />)
    for (let at = 1032; at <= 3000; at += 16) frames.tick(at)
    expect(onRollComplete).toHaveBeenCalled()
    unmount()
  })

  it('exposes the presented showcase face for the browser trajectory recording', () => {
    const frames = frameDriver()
    const onPreviewFace = vi.fn()
    const art = Array.from({ length: 6 }, (_, index) => ({
      face: index + 1,
      issueId: 100 + index,
      threadId: 900 + index,
      coverUrl: null,
      identityLabel: `Fixture ${index + 1}`,
    }))
    const { container, unmount } = render(
      <Dice3D sides={6} value={1} faceArt={art} onPreviewFace={onPreviewFace} />,
    )
    frames.tick(1000)
    const shownFace = Number(container.querySelector('.dice-3d')?.getAttribute('data-showcase-face'))
    expect(shownFace).toBeGreaterThanOrEqual(1)
    expect(shownFace).toBeLessThanOrEqual(6)
    expect(onPreviewFace).toHaveBeenCalledWith(shownFace)
    unmount()
  })
})
