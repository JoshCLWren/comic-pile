import { buildDieSurface } from './diceGeometry'
import { paintFaceText } from './diceFaceLayout'
import * as THREE from 'three'
import type { DiceRenderGlobalConfig } from './diceTypes'

type ResolvedDiceConfig = DiceRenderGlobalConfig

/**
 * Paints the numbered face atlas. Faces are drawn into a tile grid; the
 * unpainted margin outside each face inset is the canonical edge material
 * sampled by the d2 rim.
 */
export function createTextureAtlas(maxNumber: number, renderConfig: ResolvedDiceConfig, hero = false) {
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

  const canvas = document.createElement('canvas')
  const cols = Math.ceil(Math.sqrt(maxNumber))
  const rows = Math.ceil(maxNumber / cols)
  // Every tile keeps an unpainted margin outside the face UV inset. That
  // margin is the canonical edge material sampled by the d2 rim; keep a thin
  // margin even if a custom render config asks for no UV inset.
  const faceInset = Math.max(uvInset, 0.01)

  const surface = buildDieSurface(maxNumber, { ...renderConfig, cols, rows, uvInset: faceInset }, hero)
  canvas.width = tileSize * cols;
  canvas.height = tileSize * rows;
  const ctx = canvas.getContext('2d')
  if (!ctx) {
    throw new Error('Unable to create 2D canvas context for dice texture atlas')
  }

  // Reserve the whole atlas for the edge material first. Only the face inset
  // of each tile is repainted with the lit face background below.
  ctx.fillStyle = edgeColor;
  ctx.fillRect(0, 0, canvas.width, canvas.height);

  for (let i = 1; i <= maxNumber; i++) {
    const col = (i - 1) % cols;
    const row = Math.floor((i - 1) / cols);
    const x = col * tileSize;
    const y = row * tileSize;
    const faceWidth = tileSize * (1 - 2 * faceInset);

    ctx.fillStyle = backgroundColor;
    ctx.fillRect(x + tileSize * faceInset, y + tileSize * faceInset, faceWidth, faceWidth);

    ctx.strokeStyle = borderColor;
    ctx.lineWidth = borderWidth;
    ctx.strokeRect(
      x + borderWidth / 2,
      y + borderWidth / 2,
      tileSize - borderWidth,
      tileSize - borderWidth,
    );

    ctx.fillStyle = textColor;

    const frame = surface.frames.get(i)
    if (!frame) continue
    paintFaceText(ctx, frame, String(i), tileSize * fontScale, renderConfig, canvas.width, canvas.height)
  }

  const texture = new THREE.CanvasTexture(canvas);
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
    cols,
    rows,
    uvInset: faceInset,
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
