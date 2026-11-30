import * as THREE from 'three'
import { getUVForNumber, type DiceTextureAtlasInfo } from './diceComicAtlas'
import type { DiceRenderGlobalConfig } from './diceTypes'

/**
 * Numbered-atlas painting and the small-solid geometry (D2/D4/D6/D8).
 * Split from the renderer for the file-size ratchet; behavior is verbatim.
 */
export type Vector3Tuple = [number, number, number]
export type Vector2Tuple = [number, number]
export type QuadFace = [Vector3Tuple, Vector3Tuple, Vector3Tuple, Vector3Tuple]
export type FaceProjection = { u: number; v: number }
export type FaceBasis = { uAxis: Vector3Tuple; vAxis: Vector3Tuple }
export type UVBounds = { uMin: number; uMax: number; vMin: number; vMax: number }
export type NormalizedUvPoint = { uNorm: number; vNorm: number }
export type TextureTileUv = { u0: number; v0: number; u1: number; v1: number }
export type ProjectedOffset = { x: number; y: number }
export type FaceRotation = { x: number; y: number; z: number }
export type DiceTextureAtlas = DiceTextureAtlasInfo
export type ResolvedDiceConfig = DiceRenderGlobalConfig

export function normalize(v: Vector3Tuple): Vector3Tuple {
  const len = Math.sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
  return [v[0] / len, v[1] / len, v[2] / len];
}

export function addTriangle(
  verts: number[],
  uvs: number[],
  inds: number[],
  v0: Vector3Tuple,
  v1: Vector3Tuple,
  v2: Vector3Tuple,
  uv0: Vector2Tuple,
  uv1: Vector2Tuple,
  uv2: Vector2Tuple,
): void {
  const idx = verts.length / 3
  verts.push(v0[0], v0[1], v0[2]);
  verts.push(v1[0], v1[1], v1[2]);
  verts.push(v2[0], v2[1], v2[2]);
  uvs.push(uv0[0], uv0[1]);
  uvs.push(uv1[0], uv1[1]);
  uvs.push(uv2[0], uv2[1]);
  inds.push(idx, idx + 1, idx + 2)
}

export function createTextureAtlas(maxNumber: number, renderConfig: ResolvedDiceConfig) {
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
    edgeColor,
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

  const canvas = document.createElement('canvas')
  const cols = Math.ceil(Math.sqrt(maxNumber))
  const rows = Math.ceil(maxNumber / cols)
  // Every tile keeps an unpainted margin outside the face UV inset. That
  // margin is the canonical edge material sampled by the d2 rim; keep a thin
  // margin even if a custom render config asks for no UV inset.
  const faceInset = Math.max(uvInset, 0.01)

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

  const texture = new THREE.CanvasTexture(canvas);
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


export function createD4Geometry(atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
  const { cols, rows, uvInset, triangleUvRadius } = atlasInfo;
  const verts: number[] = []
  const uvs: number[] = []
  const inds: number[] = []

  const scale = 1 / Math.sqrt(3);
  const v: Vector3Tuple[] = [
    [scale, scale, scale],
    [scale, -scale, -scale],
    [-scale, scale, -scale],
    [-scale, -scale, scale]
  ];

  const faces = [
    [0, 2, 1, 1],
    [0, 1, 3, 2],
    [0, 3, 2, 3],
    [1, 2, 3, 4]
  ];

  for (let i = 0; i < faces.length; i++) {
    const f = faces[i];
    const uv = getUVForNumber(f[3], cols, rows, uvInset);
    const cx = (uv.u0 + uv.u1) / 2;
    const cy = (uv.v0 + uv.v1) / 2;
    const rx = (uv.u1 - uv.u0) * triangleUvRadius;
    const ry = (uv.v1 - uv.v0) * triangleUvRadius;

    addTriangle(
      verts,
      uvs,
      inds,
      v[f[0]],
      v[f[1]],
      v[f[2]],
      [cx, cy + ry],
      [cx - rx, cy - ry],
      [cx + rx, cy - ry]
    );
  }

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(verts), 3));
  geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array(uvs), 2));
  geometry.setIndex(new THREE.BufferAttribute(new Uint16Array(inds), 1));
  geometry.computeVertexNormals();
  return geometry;
}


/**
 * A real two-sided coin: circular faces, raised shoulders and a thick rim.
 * Both numbered faces use the same texture atlas as the other dice. No d6
 * fallback, no extra numbers, and no additional WebGL scene or dependencies.
 */
export function createD2Geometry(atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
  const { cols, rows, uvInset } = atlasInfo
  const verts: number[] = []
  const uvs: number[] = []
  const inds: number[] = []
  const segments = 64
  const faceRadius = 0.86
  const rimRadius = 0.96
  const faceZ = 0.15
  const rimZ = 0.075
  // Sample the unpainted margin of tile 1 (halfway through its inset) for the
  // canonical edge material. A tile interior always carries the lit face
  // background, so a fixed corner UV cannot represent the rim.
  const edgeUv: Vector2Tuple = [
    uvInset / (2 * cols),
    1 - uvInset / (2 * rows),
  ]

  function point(radius: number, z: number, angle: number): Vector3Tuple {
    return [radius * Math.cos(angle), radius * Math.sin(angle), z]
  }

  function faceUv(number: 1 | 2, x: number, y: number): Vector2Tuple {
    const tile = getUVForNumber(number, cols, rows, uvInset)
    // Face 2 is viewed after an X-axis half-turn. Invert the local Y UV so
    // the numeral is upright on landing, rather than upside down.
    return [
      (tile.u0 + tile.u1) / 2 + x * (tile.u1 - tile.u0) * 0.5,
      (tile.v0 + tile.v1) / 2 + (number === 2 ? -y : y) * (tile.v1 - tile.v0) * 0.5,
    ]
  }

  function edgeQuad(a: Vector3Tuple, b: Vector3Tuple, c: Vector3Tuple, d: Vector3Tuple) {
    addTriangle(verts, uvs, inds, a, b, c, edgeUv, edgeUv, edgeUv)
    addTriangle(verts, uvs, inds, a, c, d, edgeUv, edgeUv, edgeUv)
  }

  for (let i = 0; i < segments; i++) {
    const a = (i / segments) * 2 * Math.PI
    const b = ((i + 1) / segments) * 2 * Math.PI
    const frontA = point(faceRadius, faceZ, a)
    const frontB = point(faceRadius, faceZ, b)
    const backA = point(faceRadius, -faceZ, a)
    const backB = point(faceRadius, -faceZ, b)
    const outerFrontA = point(rimRadius, rimZ, a)
    const outerFrontB = point(rimRadius, rimZ, b)
    const outerBackA = point(rimRadius, -rimZ, a)
    const outerBackB = point(rimRadius, -rimZ, b)

    // The only two numbered faces, with opposite outward normals.
    addTriangle(
      verts, uvs, inds,
      [0, 0, faceZ], frontA, frontB,
      faceUv(1, 0, 0),
      faceUv(1, frontA[0], frontA[1]),
      faceUv(1, frontB[0], frontB[1]),
    )
    addTriangle(
      verts, uvs, inds,
      [0, 0, -faceZ], backB, backA,
      faceUv(2, 0, 0),
      faceUv(2, backB[0], backB[1]),
      faceUv(2, backA[0], backA[1]),
    )

    // Raised shoulders join the broad faces to the narrower, flat rim.
    edgeQuad(frontA, outerFrontA, outerFrontB, frontB)
    edgeQuad(outerFrontA, outerBackA, outerBackB, outerFrontB)
    edgeQuad(outerBackA, backA, backB, outerBackB)
  }

  const geometry = new THREE.BufferGeometry()
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(verts), 3))
  geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array(uvs), 2))
  geometry.setIndex(new THREE.BufferAttribute(new Uint16Array(inds), 1))
  geometry.computeVertexNormals()
  return geometry
}

export function createD6Geometry(atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
  const { cols, rows, uvInset } = atlasInfo;
  const verts: number[] = []
  const uvs: number[] = []
  const inds: number[] = []
  const s = 0.9;

  const corners: Vector3Tuple[] = [
    [-s, -s, -s],
    [s, -s, -s],
    [s, s, -s],
    [-s, s, -s],
    [-s, -s, s],
    [s, -s, s],
    [s, s, s],
    [-s, s, s]
  ];

  const faces = [
    [4, 5, 6, 7, 1],
    [1, 0, 3, 2, 6],
    [5, 1, 2, 6, 3],
    [0, 4, 7, 3, 4],
    [7, 6, 2, 3, 2],
    [0, 1, 5, 4, 5]
  ];

  for (let i = 0; i < faces.length; i++) {
    const f = faces[i];
    const uv = getUVForNumber(f[4], cols, rows, uvInset);
    const idx = verts.length / 3;

    verts.push(corners[f[0]][0], corners[f[0]][1], corners[f[0]][2]);
    verts.push(corners[f[1]][0], corners[f[1]][1], corners[f[1]][2]);
    verts.push(corners[f[2]][0], corners[f[2]][1], corners[f[2]][2]);
    verts.push(corners[f[3]][0], corners[f[3]][1], corners[f[3]][2]);

    uvs.push(uv.u0, uv.v0);
    uvs.push(uv.u1, uv.v0);
    uvs.push(uv.u1, uv.v1);
    uvs.push(uv.u0, uv.v1);

    inds.push(idx, idx + 1, idx + 2, idx, idx + 2, idx + 3);
  }

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(verts), 3));
  geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array(uvs), 2));
  geometry.setIndex(new THREE.BufferAttribute(new Uint16Array(inds), 1));
  geometry.computeVertexNormals();
  return geometry;
}

export function createD8Geometry(atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
  const { cols, rows, uvInset, triangleUvRadius } = atlasInfo;
  const verts: number[] = []
  const uvs: number[] = []
  const inds: number[] = []
  const a = 1.0;

  const v: Vector3Tuple[] = [
    [0, a, 0],
    [0, -a, 0],
    [a, 0, 0],
    [-a, 0, 0],
    [0, 0, a],
    [0, 0, -a]
  ];

  const faces = [
    [0, 4, 2, 1],
    [0, 2, 5, 2],
    [0, 5, 3, 3],
    [0, 3, 4, 4],
    [1, 2, 4, 5],
    [1, 5, 2, 6],
    [1, 3, 5, 7],
    [1, 4, 3, 8]
  ];

  for (let i = 0; i < faces.length; i++) {
    const f = faces[i];
    const uv = getUVForNumber(f[3], cols, rows, uvInset);
    const cx = (uv.u0 + uv.u1) / 2;
    const cy = (uv.v0 + uv.v1) / 2;
    const rx = (uv.u1 - uv.u0) * triangleUvRadius;
    const ry = (uv.v1 - uv.v0) * triangleUvRadius;

    addTriangle(verts, uvs, inds, v[f[0]], v[f[1]], v[f[2]], [cx, cy + ry], [cx - rx, cy - ry], [cx + rx, cy - ry]);
  }

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(verts), 3));
  geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array(uvs), 2));
  geometry.setIndex(new THREE.BufferAttribute(new Uint16Array(inds), 1));
  geometry.computeVertexNormals();
  return geometry;
}

