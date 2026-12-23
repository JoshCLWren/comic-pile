import { act, render } from '../test/renderWithQueryClient'
import { expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { getFaceRotation, getProjectedCenterOffsetPx } from '../components/diceProjection'
import { DEFAULT_DICE_RENDER_CONFIG, getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import { cast } from '../utils/cast'

import { ObservedDie as Dice3D, diceMock, installDice3DHarness } from './testUtils/dice3dHarness'
import { registerIdleClockRegression } from './testUtils/dice3dIdleClockRegression'
import { faceHeight, LOWEST_WINNER, registerDice3DThrowMotionRegression, THROW_LIMIT_MS } from './testUtils/dice3dThrowMotionRegression'
installDice3DHarness()
registerDice3DThrowMotionRegression()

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
  const { unmount } = render(<Dice3D sides={6} value={2} lockMotion />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  unmount()
  const solid = new THREE.BoxGeometry(1, 1, 1).toNonIndexed()
  expect(solid.getIndex()).toBeNull()
  const mesh = new THREE.Mesh(new THREE.BufferGeometry(), new THREE.MeshStandardMaterial())
  expect(getProjectedCenterOffsetPx(mesh, new THREE.PerspectiveCamera(50, 1, 0.1, 100), 200, 200)).toEqual({ x: 0, y: 0 })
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
  expect(Math.abs(diceMock.lastMesh?.rotation.x ?? 0)).toBeGreaterThan(0)
  rerender(<Dice3D sides={6} value={1} freeze onRollComplete={onRollComplete} />)
  for (let frame = 1; frame <= 60; frame++) nextFrame?.(frame * 16)
  // The frozen die eases onto the front face and snaps exactly onto it, so the
  // resumed tumble starts from the settled pose rather than the rolling one.
  expect(onRollComplete).toHaveBeenCalledTimes(1)
  expect(diceMock.lastMesh?.rotation.set).toHaveBeenCalled()
  rerender(<Dice3D sides={6} value={4} isRolling />)
  const resumedX = diceMock.lastMesh?.rotation.x ?? 0
  // Continue on the same monotonic renderer clock.
  nextFrame?.(976)
  expect(Math.abs((diceMock.lastMesh?.rotation.x ?? 0) - resumedX)).toBeGreaterThan(0)
  rerender(<Dice3D sides={6} value={5} />)
  nextFrame?.(992)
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
  // SAFETY: the projection util is called with intentionally empty mesh/camera stubs to exercise its error fallback.
  expect(getProjectedCenterOffsetPx({} as THREE.Mesh, {} as THREE.PerspectiveCamera, 200, 200)).toEqual({ x: 0, y: 0 })
  expect(getFaceRotation(1, null)).toEqual({ x: 0, y: 0, z: 0 })
})

it('projects a populated box and resolves a known face normal', () => {
  const normal = new THREE.Vector3(0, 0, 1)
  const rotation = getFaceRotation(1, new Map([[1, normal]]))
  expect(Math.abs(rotation.x) + Math.abs(rotation.y) + Math.abs(rotation.z)).toBe(0)
  const mesh = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshStandardMaterial())
  const camera = new THREE.PerspectiveCamera(50, 2, 0.1, 100)
  camera.position.z = 4
  camera.updateMatrixWorld(true)
  expect(getProjectedCenterOffsetPx(mesh, camera, 200, 100)).toEqual({ x: -0, y: 0 })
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
  for (let frame = 1; frame <= 60; frame++) nextFrame?.(frame * 16)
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
    const { container, rerender, unmount } = render(<Dice3D sides={20} value={7} />)
    const mesh = diceMock.lastMesh
    frames.tick(100)
    const settled = { x: mesh?.rotation.x, y: mesh?.rotation.y, z: mesh?.rotation.z }
    frames.tick(116)
    expect({ x: mesh?.rotation.x, y: mesh?.rotation.y, z: mesh?.rotation.z }).not.toEqual(settled)
    rerender(<Dice3D sides={20} value={7} reducedMotion />)
    frames.tick(200)
    // Reduced motion settles the commanded face in one frame instead of
    // easing the die toward it: the settle is complete, not mid-flight.
    expect(container.querySelector('.dice-3d')).toHaveAttribute('data-motion', 'idle')
    const still = { x: mesh?.rotation.x, y: mesh?.rotation.y, z: mesh?.rotation.z }
    frames.tick(216)
    expect({ x: mesh?.rotation.x, y: mesh?.rotation.y, z: mesh?.rotation.z }).toEqual(still)
    rerender(<Dice3D sides={20} value={7} reducedMotion={false} idlePaused />)
    frames.tick(300)
    expect({ x: mesh?.rotation.x, y: mesh?.rotation.y, z: mesh?.rotation.z }).toEqual(still)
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

        // The face is only reached by a throw, never at once.
        frames.tick(1000)
        frames.tick(1160)
        const mesh = diceMock.lastMesh
        expect(onSettled).not.toHaveBeenCalled()

        // Advance on the renderer's own clock, frame by frame to one frame past the throw envelope.
        for (let at = 1160 + FRAME_INTERVAL_MS; at <= 1000 + THROW_LIMIT_MS; at += FRAME_INTERVAL_MS) frames.tick(at)
        expect(onSettled).toHaveBeenCalledTimes(1)
        expect(onSettled).toHaveBeenCalledWith(token, face)

        const root = container.querySelector('.dice-3d')
        expect(root).toHaveAttribute('data-settled-face', String(face))
        expect(root).toHaveAttribute('data-settled-issue-id', String(face === 1 ? 0 : 1000 + face - 1))
        expect(root).toHaveAttribute('data-settled-thread-id', String(8000 + face - 1))
        expect(root).toHaveAttribute('data-settled-label', `Fixture ${sides}/${face}`)
        expect(root).toHaveAttribute('data-motion', 'settled')

        expect(faceHeight(face, sides, true), `d${sides} face ${face}`).toBeGreaterThan(LOWEST_WINNER)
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

  it('shrinks the stage-wide canvas after a reduced-motion landing (#7916)', () => {
    const frames = frameDriver()
    const onSettled = vi.fn()
    const { container, rerender } = render(<div className="roll-stage"><Dice3D sides={6} value={1} reducedMotion /></div>)
    const stage = container.querySelector('.roll-stage')!
    const box = container.querySelector('.dice-3d')!
    Object.defineProperty(box, 'clientWidth', { configurable: true, value: 200 })
    Object.defineProperty(box, 'clientHeight', { configurable: true, value: 240 })
    vi.spyOn(stage, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 800, 600))
    vi.spyOn(box, 'getBoundingClientRect').mockReturnValue(new DOMRect(300, 180, 200, 240))
    rerender(<div className="roll-stage"><Dice3D sides={6} value={1} reducedMotion isRolling /></div>)
    frames.tick(1000)
    expect(diceMock.setSizeCalls.at(-1)).toEqual([800, 600])
    rerender(<div className="roll-stage"><Dice3D sides={6} value={1} reducedMotion onSettled={onSettled}
      spin={{ token: 7916, face: 2, issueId: 1002, threadId: 2 }} /></div>)
    frames.tick(1016)
    expect(onSettled).toHaveBeenCalledWith(7916, 2)
    expect(diceMock.setSizeCalls.at(-1)).toEqual([200, 240])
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
    for (let at = 1500 + FRAME_INTERVAL_MS; at <= 1000 + THROW_LIMIT_MS; at += FRAME_INTERVAL_MS) frames.tick(at)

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
    const settleCalls = mesh ? vi.mocked(mesh.rotation.set).mock.calls.length : 0

    frames.tick(1000)
    frames.tick(1016)
    expect(container.querySelector('.dice-3d')).toHaveAttribute('data-motion', 'settled')
    expect(mesh?.rotation.set).toHaveBeenCalledWith(Math.PI, 0, 0)
    expect(mesh && vi.mocked(mesh.rotation.set).mock.calls.length).toBe(settleCalls)
    unmount()
  })
})
