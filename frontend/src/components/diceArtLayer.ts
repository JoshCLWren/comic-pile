import type * as THREE from 'three'
import { coverUrlForDisplay, coverUrlForHeroFallback, isSafeCoverUrl, rememberLoadedCoverImage } from '../utils/coverImageSource'
import type { ResolvedDiceFaceArt } from './diceFaceArt'
import { getNumberFromUv } from './diceComicAtlas'
import { buildFaceFrames, faceFacing, getFaceBox, multiplyMatrices, orientFaceArtFrame, planeMatrix, type FaceBox, type FaceFrame } from './diceArtProjection'

/**
 * Firefox can rasterize clipped art before applying matrix3d. A 128px basis
 * softened even large covers on the 224px-wide d10 winner (#7087). The
 * 900px hero stage also projects a settled d6 face wider than 512px.
 * Keep the box and planeMatrix denominator paired so geometry is unchanged.
 */
const BOX_SIZE = 1024
/** Shrink the clip outline so a thin seam of the die body frames the art. */
const SEAM_INSET = 0.93
/**
 * Dice with this many faces or more draw art on the winning face only: faces on
 * a d50 or d100 are a few pixels wide, so per-face art would be unreadable.
 */
export const WINNER_ONLY_MIN_SIDES = 50

export interface DiceArtMatrixSource {
  matrixWorld: { elements: ArrayLike<number> }
  updateMatrixWorld(force?: boolean): void
}

export interface DiceArtCameraSource {
  matrixWorldInverse: { elements: ArrayLike<number> }
  projectionMatrix: { elements: ArrayLike<number> }
  updateMatrixWorld(force?: boolean): void
}

interface ArtFace {
  frame: FaceFrame
  image: HTMLImageElement
  seam: HTMLDivElement
  artBox: FaceBox
  seamBox: FaceBox
  lastSeamTransform: string
  seamVisible: boolean
  lastTransform: string
  lastBrightness: string
  visible: boolean
}

/**
 * DOM layer that paints each face's cover as a plain image element projected with CSS
 * `matrix3d` (#6104). It never reads cover pixels, so cross-origin art that
 * sends no CORS headers still renders. Faces without art, or whose image fails,
 * keep the numeral already painted in the WebGL atlas beneath.
 */
export class DiceArtLayer {
  readonly root: HTMLDivElement
  private faces: ArtFace[] = []
  private winnerOnly = false
  private winningFace = 1
  private hidden = false

  constructor(container: HTMLElement) {
    this.root = document.createElement('div')
    this.root.className = 'dice-art-layer'
    this.root.setAttribute('data-testid', 'dice-art-layer')
    this.root.setAttribute('aria-hidden', 'true')
    Object.assign(this.root.style, {
      position: 'absolute',
      top: '50%',
      left: '50%',
      pointerEvents: 'none',
      transform: 'translate(-50%, -50%)',
    })
    container.appendChild(this.root)
  }

  /** Match the WebGL canvas box and its optical-centring transform. */
  syncBox(width: number, height: number, transform: string): void {
    if (this.root.style.width !== `${width}px`) this.root.style.width = `${width}px`
    if (this.root.style.height !== `${height}px`) this.root.style.height = `${height}px`
    if (transform && this.root.style.transform !== transform) this.root.style.transform = transform
  }

  /**
   * Replace the art set. Resolves once every cover image has loaded or failed,
   * or immediately when there is nothing to load. Callers guard against stale
   * resolutions with their own generation counter.
   */
  setFaces(
    frames: ReadonlyMap<number, FaceFrame>,
    art: readonly ResolvedDiceFaceArt[],
    sides: number,
  ): Promise<void> {
    this.clear()
    this.winnerOnly = sides >= WINNER_ONLY_MIN_SIDES
    const settled: Promise<void>[] = []

    for (const entry of art) {
      const frame = frames.get(entry.face)
      if (entry.state !== 'art' || !entry.coverUrl || !frame) continue
      const heroSrc = coverUrlForDisplay(entry.coverUrl, 'hero')
      if (heroSrc === null || !isSafeCoverUrl(heroSrc)) continue
      const artBox = getFaceBox(frame, SEAM_INSET, BOX_SIZE)
      const seamBox = getFaceBox(frame, 1, BOX_SIZE)
      const seam = document.createElement('div')
      seam.dataset.dieSeam = String(entry.face)
      seam.style.cssText = [
        'position:absolute', 'left:0', 'top:0', `width:${seamBox.width}px`, `height:${seamBox.height}px`,
        'transform-origin:0 0', 'pointer-events:none', 'visibility:hidden',
        'background:var(--die-edge, #161c24)', `clip-path:${seamBox.clip}`,
      ].join(';')
      const image = document.createElement('img')
      image.alt = ''
      image.draggable = false
      image.decoding = 'async'
      image.loading = 'eager'
      // Only the initial primary face should compete for high-priority
      // bandwidth. Other faces still need ordinary preloading for rotation.
      if (entry.face === this.winningFace) image.fetchPriority = 'high'
      image.dataset.dieFace = String(entry.face)
      image.dataset.state = 'loading'
      image.style.cssText = [
        'position:absolute', 'left:0', 'top:0', `width:${artBox.width}px`, `height:${artBox.height}px`,
        'object-fit:cover', 'object-position:center top', 'max-width:none', 'transform-origin:0 0', 'pointer-events:none', 'user-select:none',
        'visibility:hidden', `clip-path:${artBox.clip}`,
      ].join(';')
      let requestedSrc = heroSrc
      const fallbackSrc = coverUrlForHeroFallback(entry.coverUrl)
      settled.push(new Promise<void>((resolve) => {
        image.addEventListener('load', () => {
          image.dataset.state = 'loaded'
          // Record the exact loaded variant so the Rate handoff can reuse it.
          // A remount still follows the browser's normal HTTP cache behavior.
          rememberLoadedCoverImage(image.currentSrc || requestedSrc, image)
          resolve()
        }, { once: true })
        image.addEventListener('error', () => {
          if (image.dataset.state === 'loading' && fallbackSrc !== null && requestedSrc !== fallbackSrc) {
            requestedSrc = fallbackSrc
            image.src = requestedSrc
            return
          }
          // Both bounded variants failed; leave the numeral under this face.
          image.dataset.state = 'error'
          image.remove()
          seam.remove()
          this.faces = this.faces.filter((face) => face.image !== image)
          resolve()
        })
      }))
      image.src = requestedSrc
      this.root.append(seam, image)
      this.faces.push({ frame, image, seam, artBox, seamBox, lastTransform: '', lastSeamTransform: '',
        lastBrightness: '', visible: false, seamVisible: false })
    }
    return Promise.all(settled).then(() => undefined)
  }

  /** Face the die is settling on or showing; used by winner-only dice. */
  setWinningFace(face: number): void {
    this.winningFace = face
  }

  /** Hide winner-only art while the die tumbles; per-face dice ignore this. */
  setHidden(hidden: boolean): void {
    this.hidden = hidden
  }

  /** Re-project every face for the current frame. */
  update(
    mesh: DiceArtMatrixSource,
    camera: DiceArtCameraSource,
    width: number,
    height: number,
  ): void {
    if (this.faces.length === 0) return
    mesh.updateMatrixWorld(true)
    camera.updateMatrixWorld(true)
    const modelView = multiplyMatrices(camera.matrixWorldInverse.elements, mesh.matrixWorld.elements)
    const clipMatrix = multiplyMatrices(camera.projectionMatrix.elements, modelView)
    for (const face of this.faces) {
      const shown = !this.winnerOnly || (!this.hidden && face.frame.face === this.winningFace)
      const facing = shown ? faceFacing(face.frame, modelView) : -1
      // A front-facing sliver is still part of the physical die; keep its art and seam
      // until the same geometric facing test that culls the mesh turns it away.
      const matrix = facing > 0
        ? planeMatrix(clipMatrix, face.frame, face.artBox, width, height, BOX_SIZE) : null
      const seamMatrix = matrix
        ? planeMatrix(clipMatrix, face.frame, face.seamBox, width, height, BOX_SIZE) : null
      const style = face.image.style
      if (!matrix || !seamMatrix) {
        if (face.visible) style.visibility = 'hidden'
        if (face.seamVisible) face.seam.style.visibility = 'hidden'
        face.visible = false
        face.seamVisible = false
        continue
      }
      if (matrix !== face.lastTransform) {
        style.transform = matrix
        face.lastTransform = matrix
      }
      if (seamMatrix !== face.lastSeamTransform) {
        face.seam.style.transform = seamMatrix
        face.lastSeamTransform = seamMatrix
      }
      const brightness = `brightness(${(0.55 + 0.45 * Math.min(1, facing)).toFixed(2)})`
      if (brightness !== face.lastBrightness) {
        style.filter = brightness
        face.lastBrightness = brightness
      }
      const seamVisible = face.image.dataset.state === 'loaded'
      if (seamVisible !== face.seamVisible) face.seam.style.visibility = seamVisible ? 'visible' : 'hidden'
      face.seamVisible = seamVisible
      if (!face.visible) style.visibility = 'visible'
      face.visible = true
    }
  }

  private clear(): void {
    this.faces = []
    this.root.replaceChildren()
  }

  dispose(): void {
    this.clear()
    this.root.remove()
  }
}

/** Reduce a built die geometry to per-face plane frames for the art layer. */
export function buildFaceFramesForDie(
  geometry: THREE.BufferGeometry,
  cols: number,
  rows: number,
  sides: number,
): Map<number, FaceFrame> {
  const index = geometry.getIndex()
  const position = geometry.getAttribute('position')
  const frames = buildFaceFrames(
    {
      position,
      uv: geometry.getAttribute('uv'),
      index,
      triangleCount: (index ? index.count : position.count) / 3,
    },
    (u, v) => getNumberFromUv(u, v, cols, rows),
    // Curved quad-sphere faces need a looser planar match than flat facets.
    sides >= 30 ? 0.5 : 0.9,
  )
  return new Map([...frames].map(([face, frame]) => [face, orientFaceArtFrame(frame)]))
}
