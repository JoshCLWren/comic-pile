import * as THREE from 'three'
import { resolveDiceFaceArt } from './diceFaceArt'
import { drawDiceSpecialFaceSymbol } from './diceSpecialFaces'
import type { DiceFaceArt, DiceRenderGlobalConfig } from './diceTypes'

import { buildDieSurface } from './diceGeometry'
import { paintFaceText, fitSymbol } from './diceFaceLayout'
export { getUVForNumber, getNumberFromUv, buildNumberNormals, createD30Geometry, createD50Geometry, createD100Geometry, type NumberNormals } from './diceUv'

const COMIC_SEAM_FALLBACK = '#161c24'

/** Use the canonical seam token when available without depending on A1 landing. */
function getComicSeamColor(): string {
  if (typeof window === 'undefined' || typeof getComputedStyle === 'undefined') {
    return COMIC_SEAM_FALLBACK
  }
  const token = getComputedStyle(document.documentElement).getPropertyValue('--die-edge').trim()
  return token || COMIC_SEAM_FALLBACK
}

const COMIC_SEAM_INSET = 0.035

export function createComicTextureAtlas(
  maxNumber: number,
  renderConfig: DiceRenderGlobalConfig,
  faceArt: readonly DiceFaceArt[] | null,
  hero = false,
) {
  const {
    tileSize,
    uvInset,
    fontScale,
    borderWidth,
    textColor,
    borderColor,
    backgroundColor,
    edgeColor,
    triangleUvRadius,
    d12UvRadius,
    d10UvPadding,
    d10AutoCenter,
    d10TopOffsetX,
    d10TopOffsetY,
    d10BottomOffsetX,
    d10BottomOffsetY,
  } = renderConfig;

  const artMode = faceArt !== null
  const faces = artMode ? resolveDiceFaceArt(faceArt, maxNumber) : []
  const seamColor = getComicSeamColor()
  const canvas = document.createElement('canvas')
  const cols = Math.ceil(Math.sqrt(maxNumber))
  const rows = Math.ceil(maxNumber / cols)

  const surface = buildDieSurface(maxNumber, { ...renderConfig, cols, rows }, hero)
  canvas.width = tileSize * cols;
  canvas.height = tileSize * rows;
  const ctx = canvas.getContext('2d')
  if (!ctx) {
    throw new Error('Unable to create 2D canvas context for dice texture atlas')
  }

  const texture = new THREE.CanvasTexture(canvas);

  function drawFaceNumber(faceNumber: number, x: number, y: number, size: number): void {
    const frame = surface.frames.get(faceNumber)
    if (!frame) return
    ctx!.fillStyle = backgroundColor
    ctx!.fillRect(x, y, size, size)
    ctx!.fillStyle = textColor
    paintFaceText(ctx!, frame, String(faceNumber), size * 0.42, renderConfig, canvas.width, canvas.height)
  }

  ctx.fillStyle = backgroundColor;
  ctx.fillRect(0, 0, canvas.width, canvas.height);

  for (let i = 1; i <= maxNumber; i++) {
    const col = (i - 1) % cols;
    const row = Math.floor((i - 1) / cols);
    const x = col * tileSize;
    const y = row * tileSize;
    const face = faces[i - 1]
    const frame = surface.frames.get(i)
    if (!frame) continue

    if (artMode && face) {
      if (face.state === 'action' && face.action) {
        // A special face is a real, typed face: keep the ordinary tile border
        // and paint the shared minimalist mark rigidly inside this tile.
        ctx.fillStyle = backgroundColor;
        ctx.fillRect(x, y, tileSize, tileSize);
        ctx.strokeStyle = borderColor;
        ctx.lineWidth = borderWidth;
        ctx.strokeRect(
          x + borderWidth / 2,
          y + borderWidth / 2,
          tileSize - borderWidth,
          tileSize - borderWidth,
        );
        drawDiceSpecialFaceSymbol(
          ctx,
          face.action.kind,
          fitSymbol(frame, face.action.kind, canvas.width, canvas.height),
          textColor,
        );
      } else if (face.state === 'unused') {
        ctx.fillStyle = seamColor;
        ctx.fillRect(x, y, tileSize, tileSize);
        ctx.fillStyle = borderColor;
        paintFaceText(ctx, frame, '—', tileSize * 0.14, renderConfig, canvas.width, canvas.height)
      } else if (face.state === 'missing-art') {
        ctx.fillStyle = backgroundColor;
        ctx.fillRect(x, y, tileSize, tileSize);
        ctx.fillStyle = textColor;
        paintFaceText(ctx, frame, String(i), tileSize * fontScale, renderConfig, canvas.width, canvas.height)
      } else if (face.coverUrl) {
        // The cover itself is a DOM image element projected over this face (#6104), so
        // WebGL never reads cross-origin pixels. This tile is only the seam
        // and the numeral fallback that shows while the image loads or if it
        // fails.
        ctx.fillStyle = seamColor;
        ctx.fillRect(x, y, tileSize, tileSize);
        const inset = Math.min(0.3, uvInset + COMIC_SEAM_INSET)
        drawFaceNumber(i, x + tileSize * inset, y + tileSize * inset, tileSize * (1 - 2 * inset))
      }
      continue
    }

    ctx.fillStyle = backgroundColor;
    ctx.fillRect(x, y, tileSize, tileSize);

    ctx.strokeStyle = borderColor;
    ctx.lineWidth = borderWidth;
    ctx.strokeRect(
      x + borderWidth / 2,
      y + borderWidth / 2,
      tileSize - borderWidth,
      tileSize - borderWidth,
    );

    ctx.fillStyle = textColor;

    paintFaceText(ctx, frame, String(i), tileSize * fontScale, renderConfig, canvas.width, canvas.height)
  }

  // The coin's rim samples the corner margin of tile 1 (see createD2Geometry).
  // Comic tiles paint that corner as part of the face, so restore the edge.
  if (maxNumber === 2) {
    const margin = tileSize * Math.max(uvInset, 0.01)
    ctx.fillStyle = edgeColor
    ctx.fillRect(0, 0, margin, margin)
  }

  /**
   * Leave only the dark border material under a loaded cover. It frames the
   * art on the die itself, so no face needs a border layer of its own (#7932).
   */
  function coverFace(faceNumber: number): void {
    ctx!.fillStyle = seamColor
    ctx!.fillRect(((faceNumber - 1) % cols) * tileSize, Math.floor((faceNumber - 1) / cols) * tileSize, tileSize, tileSize)
    texture.needsUpdate = true
  }

  // Avoid mipmap/tile bleeding artifacts on tiny dice faces (mobile rating view).
  texture.generateMipmaps = false;
  texture.minFilter = THREE.LinearFilter;
  texture.magFilter = THREE.LinearFilter;
  texture.wrapS = THREE.ClampToEdgeWrapping;
  texture.wrapT = THREE.ClampToEdgeWrapping;
  texture.needsUpdate = true;
  return {
    ...surface,
    texture,
    coverFace,
    cols,
    rows,
    uvInset,
    triangleUvRadius,
    d12UvRadius,
    d10UvPadding,
    d10AutoCenter,
    d10TopOffsetX,
    d10TopOffsetY,
    d10BottomOffsetX,
    d10BottomOffsetY,
  };
}
