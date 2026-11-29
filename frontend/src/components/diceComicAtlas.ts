import * as THREE from 'three'
import { getSquareCoverCrop, resolveDiceFaceArt } from './diceFaceArt'
import type { DiceFaceArt, DiceRenderGlobalConfig } from './diceTypes'
import { defaultHttpClient } from '../services/httpClient'

type Vector3Tuple = [number, number, number]
type TextureTileUv = { u0: number; v0: number; u1: number; v1: number }

export type NumberNormals = Map<number, THREE.Vector3>

interface ArtworkReadyControl {
  resolve: () => void
}

export interface DiceTextureAtlasInfo {
  texture: THREE.CanvasTexture
  cols: number
  rows: number
  uvInset: number
  triangleUvRadius: number
  d12UvRadius: number
  d10UvPadding: number
  d10AutoCenter: boolean
  d10TopOffsetX: number
  d10TopOffsetY: number
  d10BottomOffsetX: number
  d10BottomOffsetY: number
  artworkReady?: Promise<void>
  cancelImageLoads?: () => void
}

export function getUVForNumber(number: number, cols: number, rows: number, uvInset = 0): TextureTileUv {
  const col = (number - 1) % cols;
  const row = Math.floor((number - 1) / cols);
  const tileU = 1 / cols;
  const tileV = 1 / rows;
  const insetU = tileU * uvInset;
  const insetV = tileV * uvInset;
  return {
    u0: col / cols + insetU,
    v0: 1 - (row + 1) / rows + insetV,
    u1: (col + 1) / cols - insetU,
    v1: 1 - row / rows - insetV
  };
}


const COMIC_SEAM_FALLBACK = '#161c24'

/** Use the canonical seam token when available without depending on A1 landing. */
function getComicSeamColor(): string {
  if (typeof window === 'undefined' || typeof getComputedStyle === 'undefined') {
    return COMIC_SEAM_FALLBACK
  }
  const token = getComputedStyle(document.documentElement).getPropertyValue('--die-edge').trim()
  return token || COMIC_SEAM_FALLBACK
}

/** Bounded decoded-image cache: only the live die's faces are ever requested. */
const COVER_IMAGE_CACHE_LIMIT = 48
const coverImageCache = new Map<string, HTMLImageElement>()
const COMIC_SEAM_INSET = 0.035

/**
 * Load a provider cover through the authenticated image proxy (#6104).
 *
 * The proxy needs the bearer token, which an `<img src>` cannot send, so the
 * bytes are fetched through the shared API client (same-origin, with auth and
 * refresh) and handed to the image as a blob URL. A blob URL is same-origin, so
 * the texture is never tainted and no CORS header is involved. A failed fetch
 * dispatches `error`, which keeps the numeric face fallback.
 */
function loadProxiedCover(image: HTMLImageElement, url: string): void {
  defaultHttpClient()
    .get<Blob>('/v2/images/proxy', { params: { url }, responseType: 'blob' })
    .then((blob) => {
      const objectUrl = URL.createObjectURL(blob)
      const release = () => URL.revokeObjectURL(objectUrl)
      image.addEventListener('load', release, { once: true })
      image.addEventListener('error', release, { once: true })
      image.src = objectUrl
    })
    .catch(() => {
      // Evict so a later attach retries instead of waiting on a dead image.
      if (coverImageCache.get(url) === image) coverImageCache.delete(url)
      image.dispatchEvent(new Event('error'))
    })
}

function getCoverImage(url: string): HTMLImageElement | null {
  if (typeof Image === 'undefined') return null
  let image = coverImageCache.get(url)
  if (!image) {
    image = new Image()
    image.decoding = 'async'
    loadProxiedCover(image, url)
    coverImageCache.set(url, image)
    if (coverImageCache.size > COVER_IMAGE_CACHE_LIMIT) {
      const oldest = coverImageCache.keys().next().value
      if (oldest) coverImageCache.delete(oldest)
    }
  }
  return image
}

export function createComicTextureAtlas(
  maxNumber: number,
  renderConfig: DiceRenderGlobalConfig,
  faceArt: readonly DiceFaceArt[] | null,
): DiceTextureAtlasInfo {
  const {
    tileSize,
    uvInset,
    fontScale,
    textOffsetX,
    textOffsetY,
    borderWidth,
    textColor,
    borderColor,
    backgroundColor,
    fontFamily,
    fontWeight,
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
  const imageListeners: Array<() => void> = []
  let imagesDisposed = false
  let pendingCovers = 0
  const artworkReadyControl: ArtworkReadyControl = { resolve: () => undefined }
  const artworkReady = new Promise<void>((resolve) => {
    artworkReadyControl.resolve = resolve
  })
  const settleCover = () => {
    pendingCovers = Math.max(0, pendingCovers - 1)
    if (pendingCovers === 0) artworkReadyControl.resolve()
  }

  const canvas = document.createElement('canvas')
  const cols = Math.ceil(Math.sqrt(maxNumber))
  const rows = Math.ceil(maxNumber / cols)

  canvas.width = tileSize * cols;
  canvas.height = tileSize * rows;
  const ctx = canvas.getContext('2d')
  if (!ctx) {
    throw new Error('Unable to create 2D canvas context for dice texture atlas')
  }

  const texture = new THREE.CanvasTexture(canvas);

  function paintCover(image: HTMLImageElement, x: number, y: number, size: number): void {
    if (imagesDisposed) return
    const crop = getSquareCoverCrop(image.naturalWidth, image.naturalHeight)
    if (!crop) return
    ctx!.drawImage(
      image,
      crop.sourceX,
      crop.sourceY,
      crop.sourceSize,
      crop.sourceSize,
      x,
      y,
      size,
      size,
    )
    texture.needsUpdate = true
  }

  function drawFaceNumber(faceNumber: number, x: number, y: number, size: number): void {
    ctx!.fillStyle = backgroundColor
    ctx!.fillRect(x, y, size, size)
    ctx!.fillStyle = textColor
    ctx!.font = `${fontWeight} ${size * 0.42}px ${fontFamily}`
    ctx!.textAlign = 'center'
    ctx!.textBaseline = 'middle'
    ctx!.fillText(faceNumber.toString(), x + size / 2, y + size / 2)
  }

  function attachCover(
    url: string,
    x: number,
    y: number,
    size: number,
    faceNumber: number,
  ): void {
    if (imagesDisposed) return
    pendingCovers += 1

    // Show the numeric face label while cover art loads so faces are never
    // blank or mistaken for a loading placeholder. On error, keep the number
    // fallback rather than leaving stale loading text.
    drawFaceNumber(faceNumber, x, y, size)

    const image = getCoverImage(url)
    if (!image) {
      settleCover()
      return
    }
    if (image.complete && image.naturalWidth > 0) {
      paintCover(image, x, y, size)
      settleCover()
      return
    }

    const detach = () => {
      image.removeEventListener('load', onLoad)
      image.removeEventListener('error', onError)
      const index = imageListeners.indexOf(detach)
      if (index >= 0) imageListeners.splice(index, 1)
    }
    const onLoad = () => {
      detach()
      paintCover(image, x, y, size)
      settleCover()
    }
    const onError = () => {
      detach()
      drawFaceNumber(faceNumber, x, y, size)
      settleCover()
    }
    image.addEventListener('load', onLoad)
    image.addEventListener('error', onError)
    imageListeners.push(detach)
  }

  ctx.fillStyle = backgroundColor;
  ctx.fillRect(0, 0, canvas.width, canvas.height);

  for (let i = 1; i <= maxNumber; i++) {
    const col = (i - 1) % cols;
    const row = Math.floor((i - 1) / cols);
    const x = col * tileSize;
    const y = row * tileSize;
    const face = faces[i - 1]

    if (artMode && face) {
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      if (face.state === 'unused') {
        ctx.fillStyle = seamColor;
        ctx.fillRect(x, y, tileSize, tileSize);
        ctx.fillStyle = borderColor;
        ctx.font = `bold ${tileSize * 0.14}px ${fontFamily}`;
        ctx.fillText('—', x + tileSize / 2, y + tileSize / 2)
      } else if (face.state === 'missing-art') {
        ctx.fillStyle = backgroundColor;
        ctx.fillRect(x, y, tileSize, tileSize);
        ctx.fillStyle = textColor;
        ctx.font = `${fontWeight} ${tileSize * fontScale}px ${fontFamily}`;
        ctx.textAlign = 'center';
        ctx.textBaseline = 'middle';
        ctx.fillText(i.toString(), x + tileSize * (0.5 + textOffsetX), y + tileSize * (0.5 + textOffsetY));
      } else if (face.coverUrl) {
        // The base remains the charcoal seam; artwork is center-cropped into
        // the polygon and the inset keeps the seam thin rather than framed.
        ctx.fillStyle = seamColor;
        ctx.fillRect(x, y, tileSize, tileSize);
        const inset = Math.min(0.3, uvInset + COMIC_SEAM_INSET)
        const artX = x + tileSize * inset
        const artY = y + tileSize * inset
        const artSize = tileSize * (1 - 2 * inset)
        attachCover(face.coverUrl, artX, artY, artSize, i)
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
    ctx.font = `${fontWeight} ${tileSize * fontScale}px ${fontFamily}`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';

    const text = i.toString();
    ctx.fillText(
      text,
      x + tileSize * (0.5 + textOffsetX),
      y + tileSize * (0.5 + textOffsetY),
    );
  }

  // An empty or fully unoccupied pool has no image requests to settle.
  if (pendingCovers === 0) artworkReadyControl.resolve()

  // Avoid mipmap/tile bleeding artifacts on tiny dice faces (mobile rating view).
  texture.generateMipmaps = false;
  texture.minFilter = THREE.LinearFilter;
  texture.magFilter = THREE.LinearFilter;
  texture.wrapS = THREE.ClampToEdgeWrapping;
  texture.wrapT = THREE.ClampToEdgeWrapping;
  texture.needsUpdate = true;
  return {
    texture,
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
    artworkReady,
    cancelImageLoads() {
      imagesDisposed = true
      for (const detach of imageListeners.slice()) detach()
      pendingCovers = 0
      artworkReadyControl.resolve()
    },
  };
}

function createQuadSphereGeometry(
  sides: number,
  latBands: number,
  lonSegs: number,
  atlasInfo: DiceTextureAtlasInfo,
): THREE.BufferGeometry {
  const { cols, rows, uvInset } = atlasInfo;
  const verts: number[] = []
  const uvs: number[] = []
  const inds: number[] = []

  const sphereVerts: Vector3Tuple[] = []
  for (let latIdx = 0; latIdx <= latBands; latIdx++) {
    const theta = (latIdx / latBands) * Math.PI
    const y = Math.cos(theta)
    const r = Math.sin(theta)
    for (let lonIdx = 0; lonIdx < lonSegs; lonIdx++) {
      const phi = (lonIdx / lonSegs) * 2 * Math.PI
      sphereVerts.push([r * Math.cos(phi), y, r * Math.sin(phi)])
    }
  }

  let faceNum = 1
  for (let latIdx = 0; latIdx < latBands; latIdx++) {
    for (let lonIdx = 0; lonIdx < lonSegs; lonIdx++) {
      const nextLon = (lonIdx + 1) % lonSegs

      const a = latIdx * lonSegs + lonIdx
      const b = latIdx * lonSegs + nextLon
      const c = (latIdx + 1) * lonSegs + nextLon
      const d = (latIdx + 1) * lonSegs + lonIdx

      const uv = getUVForNumber(faceNum, cols, rows, uvInset)
      const idx = verts.length / 3

      verts.push(
        sphereVerts[a][0], sphereVerts[a][1], sphereVerts[a][2],
        sphereVerts[b][0], sphereVerts[b][1], sphereVerts[b][2],
        sphereVerts[c][0], sphereVerts[c][1], sphereVerts[c][2],
        sphereVerts[d][0], sphereVerts[d][1], sphereVerts[d][2],
      )
      uvs.push(uv.u0, uv.v0, uv.u1, uv.v0, uv.u1, uv.v1, uv.u0, uv.v1)
      inds.push(idx, idx + 1, idx + 2, idx, idx + 2, idx + 3)

      faceNum++
    }
  }

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(verts), 3));
  geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array(uvs), 2));
  geometry.setIndex(new THREE.BufferAttribute(new Uint16Array(inds), 1));
  geometry.computeVertexNormals();
  return geometry;
}

export function createD30Geometry(atlasInfo: DiceTextureAtlasInfo): THREE.BufferGeometry {
  return createQuadSphereGeometry(30, 3, 10, atlasInfo)
}

export function createD50Geometry(atlasInfo: DiceTextureAtlasInfo): THREE.BufferGeometry {
  return createQuadSphereGeometry(50, 5, 10, atlasInfo)
}

export function createD100Geometry(atlasInfo: DiceTextureAtlasInfo): THREE.BufferGeometry {
  return createQuadSphereGeometry(100, 10, 10, atlasInfo)
}


function getNumberFromUv(u: number, v: number, cols: number, rows: number): number {
  const col = Math.max(0, Math.min(cols - 1, Math.floor(u * cols)))
  const row = Math.max(0, Math.min(rows - 1, Math.floor((1 - v) * rows)))
  return row * cols + col + 1
}

export function buildNumberNormals(
  geometry: THREE.BufferGeometry,
  cols: number,
  rows: number,
): NumberNormals {
  const position = geometry.getAttribute('position')
  const uv = geometry.getAttribute('uv')
  const index = geometry.getIndex()
  const normals = new Map<number, THREE.Vector3>()
  const counts = new Map<number, number>()

  const triangleCount = index ? index.count / 3 : position.count / 3

  for (let i = 0; i < triangleCount; i++) {
    const a = index ? index.getX(i * 3) : i * 3
    const b = index ? index.getX(i * 3 + 1) : i * 3 + 1
    const c = index ? index.getX(i * 3 + 2) : i * 3 + 2

    const ax = position.getX(a)
    const ay = position.getY(a)
    const az = position.getZ(a)
    const bx = position.getX(b)
    const by = position.getY(b)
    const bz = position.getZ(b)
    const cx = position.getX(c)
    const cy = position.getY(c)
    const cz = position.getZ(c)

    const ab = new THREE.Vector3(bx - ax, by - ay, bz - az)
    const ac = new THREE.Vector3(cx - ax, cy - ay, cz - az)
    const normal = new THREE.Vector3().crossVectors(ab, ac).normalize()

    const u = (uv.getX(a) + uv.getX(b) + uv.getX(c)) / 3
    const v = (uv.getY(a) + uv.getY(b) + uv.getY(c)) / 3
    const number = getNumberFromUv(u, v, cols, rows)

    const current = normals.get(number) ?? new THREE.Vector3()
    current.add(normal)
    normals.set(number, current)
    counts.set(number, (counts.get(number) ?? 0) + 1)
  }

  for (const [number, normal] of normals.entries()) {
    normal.divideScalar(counts.get(number) ?? 1).normalize()
  }

  return normals
}

