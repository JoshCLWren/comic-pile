import type * as THREE from 'three'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import type { ResolvedDiceFaceArt } from './diceFaceArt'
import { getNumberFromUv } from './diceComicAtlas'
import { buildFaceFrames, getFaceArtCrop, matMul, multiplyMatrices, orientFaceArtFrame, planeMatrix, projectFace, type FaceFrame, type FaceArtCrop, type FrameProjection } from './diceArtProjection'

/** Edge of the unprojected image box in CSS px; matrix3d scales it to the face. */
const BOX_SIZE = 128
/** Shrink the clip outline so a thin seam of the die body frames the art. */
const SEAM_INSET = 0.93
/** Faces more edge-on than this are hidden (and cannot show a stretched sliver). */
const MIN_FACING = 0.04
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
  crop: FaceArtCrop
  lastTransform: string
  lastBrightness: string
  visible: boolean
}

/** Source-cover crop for a face whose artwork has not reported source size yet. */
function fullBoxCrop(boxWidth: number, boxHeight: number): FaceArtCrop {
  return { u: 0, v: 0, width: boxWidth, height: boxHeight }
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
    this.root.style.width = `${width}px`
    this.root.style.height = `${height}px`
    if (transform) this.root.style.transform = transform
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
      const seam = document.createElement('div')
      seam.dataset.dieSeam = String(entry.face)
      seam.style.cssText = [
        'position:absolute', 'left:0', 'top:0', `width:${BOX_SIZE}px`, `height:${BOX_SIZE}px`,
        'transform-origin:0 0', 'pointer-events:none', 'visibility:hidden',
        'background:var(--die-edge, #161c24)', `clip-path:${clipPath(frame, 1)}`,
      ].join(';')
      const image = document.createElement('img')
      image.alt = ''
      image.draggable = false
      image.decoding = 'async'
      image.loading = 'eager'
      image.dataset.dieFace = String(entry.face)
      image.dataset.state = 'loading'
      image.style.cssText = [
        'position:absolute', 'left:0', 'top:0', `width:${BOX_SIZE}px`, `height:${BOX_SIZE}px`,
        'object-fit:cover', 'transform-origin:0 0', 'pointer-events:none', 'user-select:none',
        'visibility:hidden', `clip-path:${clipPath(frame, SEAM_INSET)}`,
      ].join(';')
      settled.push(new Promise<void>((resolve) => {
        image.addEventListener('load', () => {
          image.dataset.state = 'loaded'
          resolve()
        }, { once: true })
        image.addEventListener('error', () => {
          // Drop the broken image so the numeral underneath stays visible.
          image.dataset.state = 'error'
          image.remove()
          seam.remove()
          this.faces = this.faces.filter((face) => face.image !== image)
          resolve()
        }, { once: true })
      }))
      image.src = coverUrlForDisplay(entry.coverUrl, 'compact') ?? entry.coverUrl
      this.root.append(seam, image)
      const oriented = frame ? orientFaceArtFrame(frame) : null
      this.faces.push({
        frame: oriented ?? frame,
        image,
        seam,
        crop: oriented && image.naturalWidth > 0 && image.naturalHeight > 0
          ? getFaceArtCrop(oriented, image.naturalWidth, image.naturalHeight)
          : fullBoxCrop(BOX_SIZE, BOX_SIZE),
        lastTransform: '',
        lastBrightness: '',
        visible: false,
      })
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
    const view: FrameProjection = {
      modelView: multiplyMatrices(camera.matrixWorldInverse.elements, mesh.matrixWorld.elements),
      projection: camera.projectionMatrix.elements,
      width,
      height,
    }
    const clipMatrix = matMul(camera.projectionMatrix.elements, view.modelView)
    for (const face of this.faces) {
      const shown = !this.winnerOnly || (!this.hidden && face.frame.face === this.winningFace)
      const projected = shown ? projectFace(face.frame, view) : null
      const matrix = projected && projected.facing > MIN_FACING
        ? planeMatrix(
          clipMatrix,
          face.frame,
          BOX_SIZE,
          BOX_SIZE,
          face.crop,
          face.image.naturalWidth > 0 ? face.image.naturalWidth : BOX_SIZE,
          face.image.naturalHeight > 0 ? face.image.naturalHeight : BOX_SIZE,
        )
        : null
      const style = face.image.style
      if (!projected || !matrix) {
        if (face.visible) style.visibility = 'hidden'
        face.seam.style.visibility = 'hidden'
        face.visible = false
        continue
      }
      if (matrix !== face.lastTransform) {
        style.transform = matrix
        face.seam.style.transform = matrix
        face.lastTransform = matrix
      }
      // Cheap Lambert-style shading so art darkens as a face turns away.
      const brightness = `brightness(${(0.55 + 0.45 * Math.min(1, projected.facing)).toFixed(2)})`
      if (brightness !== face.lastBrightness) {
        style.filter = brightness
        face.lastBrightness = brightness
      }
      // Only cover the atlas numeral once a real image has loaded. The full
      // projected polygon supplies a charcoal rim independent of atlas UVs.
      face.seam.style.visibility = face.image.dataset.state === 'loaded' ? 'visible' : 'hidden'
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

function clipPath(frame: FaceFrame, inset: number): string {
  const points = frame.outline.map(([a, b]) => {
    const x = (1 + a * inset) * 50
    const y = (1 - b * inset) * 50
    return `${x.toFixed(2)}% ${y.toFixed(2)}%`
  })
  return points.length >= 3 ? `polygon(${points.join(',')})` : 'none'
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
  return buildFaceFrames(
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
}
