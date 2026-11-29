import { useRef, useEffect, useLayoutEffect, useState } from 'react'
import * as THREE from 'three'
import { buildD10Faces } from './d10Geometry'
import { getDiceRenderConfigForSides, NIGHT_SHIFT_DIE_COLOR } from './diceRenderConfig'
import ImageWithLoading from './ImageWithLoading'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import { getWinningDiceFaceArt } from './diceFaceArt'
import {
  buildNumberNormals,
  createComicTextureAtlas,
  createD30Geometry,
  createD50Geometry,
  createD100Geometry,
  getUVForNumber,
  type DiceTextureAtlasInfo,
  type NumberNormals,
} from './diceComicAtlas'
import type {
  Dice3DProps,
  DiceFaceArt,
  DiceRenderGlobalConfig,
  DiceSide,
  DiceSpinCommand,
} from './diceTypes'
import { isDiceSide } from './diceTypes'
import { isFunction, isWindowDefined } from '../utils/runtimeChecks'

type Vector3Tuple = [number, number, number]
type Vector2Tuple = [number, number]
type QuadFace = [Vector3Tuple, Vector3Tuple, Vector3Tuple, Vector3Tuple]
type FaceProjection = { u: number; v: number }
type FaceBasis = { uAxis: Vector3Tuple; vAxis: Vector3Tuple }
type UVBounds = { uMin: number; uMax: number; vMin: number; vMax: number }
type NormalizedUvPoint = { uNorm: number; vNorm: number }
type TextureTileUv = { u0: number; v0: number; u1: number; v1: number }
type ProjectedOffset = { x: number; y: number }
type FaceRotation = { x: number; y: number; z: number }
type DiceTextureAtlas = DiceTextureAtlasInfo
type ResolvedDiceConfig = DiceRenderGlobalConfig

function normalize(v: Vector3Tuple): Vector3Tuple {
  const len = Math.sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
  return [v[0] / len, v[1] / len, v[2] / len];
}

function addTriangle(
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

function createTextureAtlas(maxNumber: number, renderConfig: ResolvedDiceConfig) {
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


function createD4Geometry(atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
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
function createD2Geometry(atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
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

function createD6Geometry(atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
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

function createD8Geometry(atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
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

function createD10Geometry(atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
  const {
    cols,
    rows,
    uvInset,
    d10UvPadding,
    d10AutoCenter,
    d10TopOffsetX,
    d10TopOffsetY,
    d10BottomOffsetX,
    d10BottomOffsetY,
  } = atlasInfo;
  const verts: number[] = []
  const uvs: number[] = []
  const inds: number[] = []

  const { faces, faceNumbers } = buildD10Faces();

  function calculateFaceCenter(quad: QuadFace): Vector3Tuple {
    const [a, b, c, d] = quad;
    const cx = (a[0] + b[0] + c[0] + d[0]) / 4;
    const cy = (a[1] + b[1] + c[1] + d[1]) / 4;
    const cz = (a[2] + b[2] + c[2] + d[2]) / 4;
    return [cx, cy, cz];
  }

  function calculateFaceNormal(a: Vector3Tuple, b: Vector3Tuple, c: Vector3Tuple): Vector3Tuple {
    const v1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    const v2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    const normal = [
      v1[1] * v2[2] - v1[2] * v2[1],
      v1[2] * v2[0] - v1[0] * v2[2],
      v1[0] * v2[1] - v1[1] * v2[0]
    ];
    const len = Math.sqrt(normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]);
    return [normal[0] / len, normal[1] / len, normal[2] / len];
  }

  function ensureOutwardQuad(quad: QuadFace): QuadFace {
    const center = calculateFaceCenter(quad);
    const [a, b, c, d] = quad;
    const normal = calculateFaceNormal(a, b, c);
    const dot = normal[0] * center[0] + normal[1] * center[1] + normal[2] * center[2];
    if (dot >= 0) {
      return quad;
    }
    return [a, d, c, b];
  }

  function calculateFaceBasis(normal: Vector3Tuple): FaceBasis {
    let arb: Vector3Tuple = [1, 0, 0]
    if (Math.abs(normal[0]) > 0.9) {
      arb = [0, 1, 0];
    }
    const cross = [
      normal[1] * arb[2] - normal[2] * arb[1],
      normal[2] * arb[0] - normal[0] * arb[2],
      normal[0] * arb[1] - normal[1] * arb[0]
    ];
    const uAxis: Vector3Tuple = [
      normal[1] * cross[2] - normal[2] * cross[1],
      normal[2] * cross[0] - normal[0] * cross[2],
      normal[0] * cross[1] - normal[1] * cross[0]
    ];
    const vAxis: Vector3Tuple = [
      normal[1] * uAxis[2] - normal[2] * uAxis[1],
      normal[2] * uAxis[0] - normal[0] * uAxis[2],
      normal[0] * uAxis[1] - normal[1] * uAxis[0]
    ];
    return { uAxis, vAxis };
  }

  function projectVertexToPlane(
    vertex: Vector3Tuple,
    center: Vector3Tuple,
    uAxis: Vector3Tuple,
    vAxis: Vector3Tuple,
  ): FaceProjection {
    const vx = vertex[0] - center[0];
    const vy = vertex[1] - center[1];
    const vz = vertex[2] - center[2];
    const u = vx * uAxis[0] + vy * uAxis[1] + vz * uAxis[2];
    const v = vx * vAxis[0] + vy * vAxis[1] + vz * vAxis[2];
    return { u, v };
  }

  function calculateUVBounds(
    projA: FaceProjection,
    projB: FaceProjection,
    projC: FaceProjection,
    projD: FaceProjection,
  ): UVBounds {
    const uMin = Math.min(projA.u, projB.u, projC.u, projD.u);
    const uMax = Math.max(projA.u, projB.u, projC.u, projD.u);
    const vMin = Math.min(projA.v, projB.v, projC.v, projD.v);
    const vMax = Math.max(projA.v, projB.v, projC.v, projD.v);
    return { uMin, uMax, vMin, vMax };
  }

  function normalizeToBounds(u: number, v: number, bounds: UVBounds): NormalizedUvPoint {
    const { uMin, uMax, vMin, vMax } = bounds;
    return {
      uNorm: uMax > uMin ? (u - uMin) / (uMax - uMin) : 0.5,
      vNorm: vMax > vMin ? (v - vMin) / (vMax - vMin) : 0.5,
    };
  }

  function clamp01(value: number): number {
    return Math.max(0, Math.min(1, value));
  }

  function mapToTextureTile(
    uNorm: number,
    vNorm: number,
    tileUv: TextureTileUv,
    tilePadding: number,
  ): FaceProjection {
    return {
      u: tileUv.u0 + (tilePadding + uNorm * (1 - tilePadding * 2)) * (tileUv.u1 - tileUv.u0),
      v: tileUv.v0 + (tilePadding + vNorm * (1 - tilePadding * 2)) * (tileUv.v1 - tileUv.v0)
    };
  }

  // Triangulate each quad into 2 triangles with proper UV mapping
  faces.forEach((rawQuad, faceIndex) => {
    const quad = ensureOutwardQuad(rawQuad);
    const [a, b, c, d] = quad;
    const number = faceNumbers[faceIndex];

    const center = calculateFaceCenter(quad);
    const normal = calculateFaceNormal(a, b, c);
    const { uAxis, vAxis } = calculateFaceBasis(normal);

    const projA = projectVertexToPlane(a, center, uAxis, vAxis);
    const projB = projectVertexToPlane(b, center, uAxis, vAxis);
    const projC = projectVertexToPlane(c, center, uAxis, vAxis);
    const projD = projectVertexToPlane(d, center, uAxis, vAxis);

    const bounds = calculateUVBounds(projA, projB, projC, projD);
    const tileUv = getUVForNumber(number, cols, rows, uvInset);

    const nA = normalizeToBounds(projA.u, projA.v, bounds);
    const nB = normalizeToBounds(projB.u, projB.v, bounds);
    const nC = normalizeToBounds(projC.u, projC.v, bounds);
    const nD = normalizeToBounds(projD.u, projD.v, bounds);

    const points = [nA, nB, nC, nD];
    let centerShiftX = 0;
    let centerShiftY = 0;

    if (d10AutoCenter) {
      const centerU = points.reduce((sum, p) => sum + p.uNorm, 0) / points.length;
      const centerV = points.reduce((sum, p) => sum + p.vNorm, 0) / points.length;
      centerShiftX = 0.5 - centerU;
      centerShiftY = 0.5 - centerV;
    }

    const groupOffsetX = number <= 5 ? d10TopOffsetX : d10BottomOffsetX;
    const groupOffsetY = number <= 5 ? d10TopOffsetY : d10BottomOffsetY;

    const adjusted = points.map((point) => ({
      uNorm: clamp01(point.uNorm + centerShiftX + groupOffsetX),
      vNorm: clamp01(point.vNorm + centerShiftY + groupOffsetY),
    }));

    const [aNorm, bNorm, cNorm, dNorm] = adjusted;
    const uvA = mapToTextureTile(aNorm.uNorm, aNorm.vNorm, tileUv, d10UvPadding);
    const uvB = mapToTextureTile(bNorm.uNorm, bNorm.vNorm, tileUv, d10UvPadding);
    const uvC = mapToTextureTile(cNorm.uNorm, cNorm.vNorm, tileUv, d10UvPadding);
    const uvD = mapToTextureTile(dNorm.uNorm, dNorm.vNorm, tileUv, d10UvPadding);

    addTriangle(verts, uvs, inds, a, b, c, [uvA.u, uvA.v], [uvB.u, uvB.v], [uvC.u, uvC.v]);
    addTriangle(verts, uvs, inds, a, c, d, [uvA.u, uvA.v], [uvC.u, uvC.v], [uvD.u, uvD.v]);
  });

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(verts), 3));
  geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array(uvs), 2));
  geometry.setIndex(new THREE.BufferAttribute(new Uint16Array(inds), 1));
  geometry.computeVertexNormals();
  return geometry;
}

function createD12Geometry(atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
  const { cols, rows, uvInset, d12UvRadius } = atlasInfo;
  const verts: number[] = []
  const uvs: number[] = []
  const inds: number[] = []

  const phi = (1 + Math.sqrt(5)) / 2;
  const a = 1 / Math.sqrt(3);
  const b = a / phi;
  const c = a * phi;

  const v: Vector3Tuple[] = [
    [a, a, a],
    [a, a, -a],
    [a, -a, a],
    [a, -a, -a],
    [-a, a, a],
    [-a, a, -a],
    [-a, -a, a],
    [-a, -a, -a],
    [0, b, c],
    [0, b, -c],
    [0, -b, c],
    [0, -b, -c],
    [b, c, 0],
    [b, -c, 0],
    [-b, c, 0],
    [-b, -c, 0],
    [c, 0, b],
    [c, 0, -b],
    [-c, 0, b],
    [-c, 0, -b]
  ];

  const faces = [
    [0, 8, 4, 14, 12, 1],
    [0, 16, 2, 10, 8, 2],
    [0, 12, 1, 17, 16, 3],
    [8, 10, 6, 18, 4, 4],
    [2, 16, 17, 3, 13, 5],
    [1, 12, 14, 5, 9, 6],
    [4, 18, 19, 5, 14, 7],
    [1, 9, 11, 3, 17, 8],
    [2, 13, 15, 6, 10, 9],
    [6, 15, 7, 19, 18, 10],
    [3, 11, 7, 15, 13, 11],
    [5, 19, 7, 11, 9, 12]
  ];

  for (let fi = 0; fi < faces.length; fi++) {
    const f = faces[fi];
    const uv = getUVForNumber(f[5], cols, rows, uvInset);
    const cx = (uv.u0 + uv.u1) / 2;
    const cy = (uv.v0 + uv.v1) / 2;
    const rx = (uv.u1 - uv.u0) * d12UvRadius;
    const ry = (uv.v1 - uv.v0) * d12UvRadius;

    const center: Vector3Tuple = [0, 0, 0]
    for (let j = 0; j < 5; j++) {
      center[0] += v[f[j]][0];
      center[1] += v[f[j]][1];
      center[2] += v[f[j]][2];
    }
    center[0] /= 5;
    center[1] /= 5;
    center[2] /= 5;

    const baseIdx = verts.length / 3;

    for (let j = 0; j < 5; j++) {
      verts.push(v[f[j]][0], v[f[j]][1], v[f[j]][2]);
      const angle = (j * 2 * Math.PI / 5) - Math.PI / 2;
      uvs.push(cx + Math.cos(angle) * rx, cy + Math.sin(angle) * ry);
    }

    verts.push(center[0], center[1], center[2]);
    uvs.push(cx, cy);
    const centerIdx = baseIdx + 5;

    for (let j = 0; j < 5; j++) {
      const next = (j + 1) % 5;
      inds.push(centerIdx, baseIdx + j, baseIdx + next);
    }
  }

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(verts), 3));
  geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array(uvs), 2));
  geometry.setIndex(new THREE.BufferAttribute(new Uint16Array(inds), 1));
  geometry.computeVertexNormals();
  return geometry;
}

function createD20Geometry(atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
  const { cols, rows, uvInset, triangleUvRadius } = atlasInfo;
  const verts: number[] = []
  const uvs: number[] = []
  const inds: number[] = []

  const t = (1 + Math.sqrt(5)) / 2;
  const s = 1.0;

  const v: Vector3Tuple[] = [
    normalize([-s, t * s, 0]),
    normalize([s, t * s, 0]),
    normalize([-s, -t * s, 0]),
    normalize([s, -t * s, 0]),
    normalize([0, -s, t * s]),
    normalize([0, s, t * s]),
    normalize([0, -s, -t * s]),
    normalize([0, s, -t * s]),
    normalize([t * s, 0, -s]),
    normalize([t * s, 0, s]),
    normalize([-t * s, 0, -s]),
    normalize([-t * s, 0, s])
  ];

  const faces = [
    [0, 11, 5, 1],
    [0, 5, 1, 2],
    [0, 1, 7, 3],
    [0, 7, 10, 4],
    [0, 10, 11, 5],
    [1, 5, 9, 6],
    [5, 11, 4, 7],
    [11, 10, 2, 8],
    [10, 7, 6, 9],
    [7, 1, 8, 10],
    [3, 9, 4, 11],
    [3, 4, 2, 12],
    [3, 2, 6, 13],
    [3, 6, 8, 14],
    [3, 8, 9, 15],
    [4, 9, 5, 16],
    [2, 4, 11, 17],
    [6, 2, 10, 18],
    [8, 6, 7, 19],
    [9, 8, 1, 20]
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

function buildGeometry(sides: number, atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
  switch (sides) {
    case 2:
      return createD2Geometry(atlasInfo);
    case 4:
      return createD4Geometry(atlasInfo);
    case 6:
      return createD6Geometry(atlasInfo);
    case 8:
      return createD8Geometry(atlasInfo);
    case 10:
      return createD10Geometry(atlasInfo);
    case 12:
      return createD12Geometry(atlasInfo);
    case 20:
      return createD20Geometry(atlasInfo);
    case 30:
      return createD30Geometry(atlasInfo);
    case 50:
      return createD50Geometry(atlasInfo);
    case 100:
      return createD100Geometry(atlasInfo);
    default:
      return createD6Geometry(atlasInfo);
  }
}

export function getFaceRotation(value: number, normalMap: NumberNormals | null): FaceRotation {
  const normal = normalMap?.get(value)
  if (!normal) {
    return { x: 0, y: 0, z: 0 }
  }

  const target = new THREE.Vector3(0, 0, 1)
  const quaternion = new THREE.Quaternion().setFromUnitVectors(normal.clone().normalize(), target)
  const euler = new THREE.Euler().setFromQuaternion(quaternion)
  return { x: euler.x, y: euler.y, z: euler.z }
}

export function getProjectedCenterOffsetPx(
  mesh: THREE.Mesh,
  camera: THREE.PerspectiveCamera,
  width: number,
  height: number,
): ProjectedOffset {
  try {
    const worldBox = new THREE.Box3().setFromObject(mesh);
    if (worldBox.isEmpty()) {
      return { x: 0, y: 0 };
    }

    const { min, max } = worldBox;
    const corners = [
      new THREE.Vector3(min.x, min.y, min.z),
      new THREE.Vector3(min.x, min.y, max.z),
      new THREE.Vector3(min.x, max.y, min.z),
      new THREE.Vector3(min.x, max.y, max.z),
      new THREE.Vector3(max.x, min.y, min.z),
      new THREE.Vector3(max.x, min.y, max.z),
      new THREE.Vector3(max.x, max.y, min.z),
      new THREE.Vector3(max.x, max.y, max.z),
    ];

    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;

    for (const corner of corners) {
      const projected = corner.project(camera);
      minX = Math.min(minX, projected.x);
      maxX = Math.max(maxX, projected.x);
      minY = Math.min(minY, projected.y);
      maxY = Math.max(maxY, projected.y);
    }

    const centerNdcX = (minX + maxX) * 0.5;
    const centerNdcY = (minY + maxY) * 0.5;

    const offsetX = -centerNdcX * (width * 0.5);
    const offsetY = centerNdcY * (height * 0.5);

    // Guard against occasional projection spikes during init/resizing.
    const maxOffset = Math.min(width, height) * 0.18;
    return {
      x: THREE.MathUtils.clamp(offsetX, -maxOffset, maxOffset),
      y: THREE.MathUtils.clamp(offsetY, -maxOffset, maxOffset),
    };
  } catch {
    return { x: 0, y: 0 };
  }
}

function lerp(start: number, end: number, alpha: number): number {
  return start + (end - start) * alpha;
}

type DiceMotionPhase = 'idle' | 'tumble' | 'spin' | 'target' | 'settled'

interface ActiveSpin {
  token: number
  face: number
  startedAt: number | null
  from: FaceRotation
  identity: Pick<DiceSpinCommand, 'issueId' | 'threadId' | 'identityLabel'>
}

/**
 * B3 motion budget. Timestamps come from the renderer's own clock, never from
 * a selection timer: the authoritative offer is already committed when a spin
 * begins. The envelope is short enough to stay responsive, but long enough to
 * show acceleration, actual comic faces and a natural deceleration.
 */
export const SPIN_DURATION_MS = 1080
export const IDLE_Y_RADIANS_PER_MS = 0.00016
export const IDLE_X_RADIANS_PER_MS = 0.00006

function easeInOutCubic(t: number): number {
  return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2
}

function prefersReducedMotionFallback(): boolean {
  return (
    isWindowDefined() &&
    isFunction(window.matchMedia) &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  )
}

/** Target rotation for a face, with d2's binary coin landing kept explicit. */
export function getSettledFaceRotation(
  face: number,
  sides: number,
  normals: NumberNormals | null,
): FaceRotation {
  if (sides === 2) return { x: face === 2 ? Math.PI : 0, y: 0, z: 0 }
  return getFaceRotation(face, normals)
}

/**
 * Content identity for the comic face projections. Callers legitimately build
 * a fresh array on every render; the GPU atlas must be rebuilt only when an
 * issue/thread/cover tuple actually changes, not when the array reference does.
 */
function serializeDiceFaceArt(faceArt: readonly DiceFaceArt[] | null | undefined): string {
  if (faceArt == null) return 'none'
  return JSON.stringify(faceArt.map((entry) => [
    entry.face,
    entry.issueId,
    entry.threadId ?? null,
    entry.coverUrl,
    entry.identityLabel ?? null,
  ]))
}

export default function Dice3D({
  sides = 6,
  value = 1,
  isRolling = false,
  freeze = false,
  lockMotion = false,
  color = NIGHT_SHIFT_DIE_COLOR,
  onRollComplete = null,
  renderConfig = null,
  faceArt = null,
  cameraDistance = 4,
  spin = null,
  onSettled = null,
  reducedMotion,
  idlePaused = false,
}: Dice3DProps) {
  const [showArtFallback, setShowArtFallback] = useState(false)
  const [artReady, setArtReady] = useState(false)
  const [settledFace, setSettledFace] = useState<number | null>(null)
  const [settledIdentity, setSettledIdentity] = useState<ActiveSpin['identity'] | null>(null)
  const containerRef = useRef<HTMLDivElement | null>(null)
  const sceneRef = useRef<THREE.Scene | null>(null)
  const cameraRef = useRef<THREE.PerspectiveCamera | null>(null)
  const rendererRef = useRef<THREE.WebGLRenderer | null>(null)
  const meshRef = useRef<THREE.Mesh | null>(null)
  const atlasRef = useRef<DiceTextureAtlas | null>(null)
  const artGenerationRef = useRef(0)
  const targetRotationRef = useRef<FaceRotation | null>(null)
  const numberNormalsRef = useRef<NumberNormals | null>(null)
  const previousSidesRef = useRef<number>(sides)
  const opticalOffsetRef = useRef<ProjectedOffset>({ x: 0, y: 0 })
  const viewportSizeRef = useRef({ w: 200, h: 200 })
  const isRollingRef = useRef<boolean>(isRolling)
  const onRollCompleteRef = useRef<(() => void) | null>(onRollComplete)
  const onSettledRef = useRef<((token: number, face: number) => void) | null>(onSettled)
  const faceArtRef = useRef(faceArt)
  const cameraDistanceRef = useRef(cameraDistance)
  const phaseRef = useRef<DiceMotionPhase>('idle')
  const lastFrameAtRef = useRef<number | null>(null)
  const idleElapsedRef = useRef(0)
  const tumbleElapsedRef = useRef(0)
  const spinRef = useRef<ActiveSpin | null>(null)
  const settledTokenRef = useRef<number | null>(null)
  const hiddenRef = useRef(false)
  const idlePausedRef = useRef(idlePaused)
  const reducedMotionRef = useRef(reducedMotion ?? prefersReducedMotionFallback())
  const faceArtSignature = serializeDiceFaceArt(faceArt)
  const spinToken = spin?.token ?? null
  isRollingRef.current = isRolling;
  onRollCompleteRef.current = onRollComplete;
  onSettledRef.current = onSettled;
  faceArtRef.current = faceArt;
  cameraDistanceRef.current = cameraDistance;
  idlePausedRef.current = idlePaused;
  reducedMotionRef.current = reducedMotion ?? prefersReducedMotionFallback();

  // Sync ref in layout so the animation loop sees it before the next frame.
  useLayoutEffect(() => {
    isRollingRef.current = isRolling;
  }, [isRolling]);

  useEffect(() => {
    if (!containerRef.current) return;

    const container = containerRef.current;
    const w = container.clientWidth || 200;
    const h = container.clientHeight || 200;
    viewportSizeRef.current = { w, h };

    const scene = new THREE.Scene();
    sceneRef.current = scene;

    const camera = new THREE.PerspectiveCamera(50, w / h, 0.1, 1000);
    camera.position.set(0, 0, Math.max(1.5, Math.min(12, cameraDistanceRef.current)));
    cameraRef.current = camera;

    let renderer: THREE.WebGLRenderer;
    try {
      renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
    } catch (e) {
      console.error('WebGL initialization failed:', e);
      sceneRef.current = null;
      cameraRef.current = null;
      setShowArtFallback(true);
      return;
    }

    renderer.setSize(w, h);
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    renderer.setClearColor(0x000000, 0);
    rendererRef.current = renderer;

    const applySize = () => {
      const nextW = container.clientWidth;
      const nextH = container.clientHeight;
      if (!nextW || !nextH) return;
      const { w: currentW, h: currentH } = viewportSizeRef.current;
      if (currentW === nextW && currentH === nextH) return;
      viewportSizeRef.current = { w: nextW, h: nextH };
      camera.aspect = nextW / nextH;
      camera.updateProjectionMatrix();
      renderer.setSize(nextW, nextH);
    };

    let resizeObserver: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      resizeObserver = new ResizeObserver(() => applySize());
      resizeObserver.observe(container);
    }

    container.appendChild(renderer.domElement);

    // Center the canvas inside its position:relative container.
    const canvas = renderer.domElement;
    canvas.style.position = 'absolute';
    canvas.style.top = '50%';
    canvas.style.left = '50%';
    canvas.style.transform = 'translate(-50%, -50%)';

    const handleContextLost = (event: Event) => {
      event.preventDefault();
      setShowArtFallback(true);
    };
    canvas.addEventListener('webglcontextlost', handleContextLost);

    const ambientLight = new THREE.AmbientLight(0xffffff, 0.7);
    scene.add(ambientLight);

    const directionalLight = new THREE.DirectionalLight(0xffffff, 0.8);
    directionalLight.position.set(5, 5, 5);
    scene.add(directionalLight);

    const fillLight = new THREE.DirectionalLight(0xffffff, 0.3);
    fillLight.position.set(-3, -3, 3);
    scene.add(fillLight);

    return () => {
      if (resizeObserver) resizeObserver.disconnect();
      canvas.removeEventListener('webglcontextlost', handleContextLost);
      if (container && renderer.domElement && renderer.domElement.parentNode) {
        renderer.domElement.parentNode.removeChild(renderer.domElement);
      }
      atlasRef.current?.cancelImageLoads?.();
      if (meshRef.current) {
        scene.remove(meshRef.current);
        if (meshRef.current.geometry) meshRef.current.geometry.dispose();
        if (meshRef.current.material) {
          if (meshRef.current.material.map) meshRef.current.material.map.dispose();
          meshRef.current.material.dispose();
        }
      }
      renderer.dispose();
    };
  }, []);

  // Hero framing can change when the reader switches denomination. Camera
  // distance is presentation only: geometry, face mapping and the authoritative
  // value are untouched (issue #6045).
  useEffect(() => {
    const camera = cameraRef.current;
    if (!camera) return;
    camera.position.set(0, 0, Math.max(1.5, Math.min(12, cameraDistance)));
    camera.updateProjectionMatrix();
  }, [cameraDistance]);

  useEffect(() => {
    if (!sceneRef.current) return;

    atlasRef.current?.cancelImageLoads?.();
    if (meshRef.current) {
      sceneRef.current.remove(meshRef.current);
      if (meshRef.current.geometry) meshRef.current.geometry.dispose();
      if (meshRef.current.material) {
        if (meshRef.current.material.map) meshRef.current.material.map.dispose();
        meshRef.current.material.dispose();
      }
    }

    const resolvedSides: DiceSide = isDiceSide(sides) ? sides : 6
    const resolvedConfig = getDiceRenderConfigForSides(resolvedSides, renderConfig);
    // Read the current descriptors through a ref: this effect is keyed on their
    // serialized content, so an equal-but-fresh array never rebuilds the mesh.
    const currentFaceArt = faceArtRef.current
    const atlasInfo: DiceTextureAtlas = currentFaceArt === null
      ? createTextureAtlas(sides, resolvedConfig)
      : createComicTextureAtlas(sides, resolvedConfig, currentFaceArt);
    atlasRef.current = atlasInfo
    const artGeneration = ++artGenerationRef.current
    setArtReady(false)
    void atlasInfo.artworkReady?.then(() => {
      if (artGenerationRef.current === artGeneration) setArtReady(true)
    })
    const geometry = buildGeometry(sides, atlasInfo);
    numberNormalsRef.current = buildNumberNormals(geometry, atlasInfo.cols, atlasInfo.rows)
    const material = new THREE.MeshStandardMaterial({
      map: atlasInfo.texture,
      // Exact provider artwork must not be tinted by the numeral-era die role.
      color: currentFaceArt === null ? color : 0xffffff,
      metalness: sides === 2 ? 0.65 : 0.15,
      roughness: sides === 2 ? 0.25 : 0.4
    });

    const mesh = new THREE.Mesh(geometry, material);
    mesh.castShadow = true;
    sceneRef.current.add(mesh);
    meshRef.current = mesh;

    previousSidesRef.current = sides;
  }, [sides, color, renderConfig, faceArtSignature]);

  useEffect(() => {
    if (!rendererRef.current) return;

    let animationFrameId: number | null = null
    lastFrameAtRef.current = null
    tumbleElapsedRef.current = 0

    const setPhase = (phase: DiceMotionPhase) => {
      phaseRef.current = phase
      containerRef.current?.setAttribute('data-motion', phase)
    }

    const handleVisibility = () => {
      hiddenRef.current = document.visibilityState === 'hidden'
      // A hidden tab must not dump its whole hidden duration into one frame.
      lastFrameAtRef.current = null
    }
    document.addEventListener('visibilitychange', handleVisibility)
    hiddenRef.current = document.visibilityState === 'hidden'

    const mesh = meshRef.current
    if (spin != null && settledTokenRef.current !== spin.token && mesh) {
      spinRef.current = {
        token: spin.token,
        face: spin.face,
        startedAt: null,
        from: { x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z },
        identity: {
          issueId: spin.issueId,
          threadId: spin.threadId,
          identityLabel: spin.identityLabel,
        },
      }
      setSettledFace(null)
      setSettledIdentity(null)
      setPhase('spin')
    } else if (spin == null && isRolling) {
      setPhase('tumble')
    } else if (spin == null && settledTokenRef.current === null) {
      setPhase(targetRotationRef.current ? 'target' : 'idle')
    }

    // The first clock sample must come from requestAnimationFrame: seeding the
    // spin with a synthetic 0 timestamp would consume its whole envelope the
    // moment the browser delivers a real (nonzero) frame time.
    const animate = (timestamp?: number) => {
      if (timestamp == null) {
        animationFrameId = requestAnimationFrame(animate)
        return
      }
      const currentMesh = meshRef.current
      if (!currentMesh) {
        animationFrameId = requestAnimationFrame(animate);
        return;
      }
      const previous = lastFrameAtRef.current
      const deltaMs = previous == null ? 16 : Math.min(60, Math.max(0, timestamp - previous))
      lastFrameAtRef.current = timestamp
      const reduced = reducedMotionRef.current
      let isStable = false

      if (lockMotion) {
        if (targetRotationRef.current) {
          const { x, y, z } = targetRotationRef.current;
          currentMesh.rotation.set(x, y, z);
          targetRotationRef.current = null;
        }
        setPhase('settled')
        isStable = true;
      } else if (phaseRef.current === 'spin' && spinRef.current) {
        const active = spinRef.current
        if (active.startedAt == null) active.startedAt = timestamp
        const elapsed = timestamp - active.startedAt
        const progress = reduced ? 1 : Math.min(1, elapsed / SPIN_DURATION_MS)
        const eased = easeInOutCubic(progress)
        const target = getSettledFaceRotation(active.face, sides, numberNormalsRef.current)
        // A sinusoidal bump adds actual revolutions while vanishing at the
        // endpoints, so acceleration/deceleration finish on the exact face.
        const bump = reduced ? 0 : Math.PI * (sides === 2 ? 4 : 2) * Math.sin(Math.PI * eased)
        currentMesh.rotation.x = lerp(active.from.x, target.x, eased) + (sides === 2 ? bump : bump * 0.35)
        currentMesh.rotation.y = lerp(active.from.y, target.y, eased) + (sides === 2 ? 0 : bump)
        currentMesh.rotation.z = lerp(active.from.z, target.z, eased) + (sides === 2 ? 0 : bump * 0.2)

        if (progress >= 1) {
          currentMesh.rotation.set(target.x, target.y, target.z)
          settledTokenRef.current = active.token
          spinRef.current = null
          setSettledFace(active.face)
          setSettledIdentity(active.identity)
          setPhase('settled')
          const onSettle = onSettledRef.current
          if (onSettle) onSettle(active.token, active.face)
          isStable = true
        }
      } else if (phaseRef.current === 'settled') {
        // The winning face stays presented; no winner keeps spinning (#6046).
        isStable = true;
      } else if (isRollingRef.current) {
        // Acceleration before the authoritative face arrives; the spin phase
        // then decelerates onto it. A d2 flips end-over-end.
        tumbleElapsedRef.current += deltaMs
        const ramp = reduced ? 0.4 : Math.min(1, 0.35 + tumbleElapsedRef.current / 320)
        currentMesh.rotation.x += deltaMs * (sides === 2 ? 0.008 : 0.004) * ramp
        if (sides !== 2) {
          currentMesh.rotation.y += deltaMs * 0.006 * ramp
          currentMesh.rotation.z += deltaMs * 0.0035 * ramp
        }
      } else if (targetRotationRef.current) {
        const { x, y, z } = targetRotationRef.current;
        const dx = x - currentMesh.rotation.x;
        const dy = y - currentMesh.rotation.y;
        const dz = z - currentMesh.rotation.z;

        currentMesh.rotation.x += dx * 0.12;
        currentMesh.rotation.y += dy * 0.12;
        currentMesh.rotation.z += dz * 0.12;

        if (Math.abs(dx) < 0.01 && Math.abs(dy) < 0.01 && Math.abs(dz) < 0.01) {
          currentMesh.rotation.set(x, y, z);
          targetRotationRef.current = null;
          const onComplete = onRollCompleteRef.current;
          if (onComplete) onComplete();
          // An initial face settle returns to idle. A face reached through an
          // authoritative spin remains presented until the next activation.
          setPhase(settledTokenRef.current != null ? 'settled' : 'idle')
          isStable = settledTokenRef.current != null;
        }
      } else if (freeze || lockMotion || reduced || hiddenRef.current || idlePausedRef.current) {
        isStable = true;
      } else {
        setPhase('idle')
        idleElapsedRef.current += deltaMs
        if (sides === 2) {
          // Keep the coin's face legible while rocking it to reveal the rim.
          currentMesh.rotation.y = Math.sin(idleElapsedRef.current * 0.00025) * 0.34
          currentMesh.rotation.z = Math.sin(idleElapsedRef.current * 0.00017) * 0.06
        } else {
          currentMesh.rotation.y += deltaMs * IDLE_Y_RADIANS_PER_MS
          currentMesh.rotation.x = Math.sin(idleElapsedRef.current * IDLE_X_RADIANS_PER_MS) * 0.14
        }
      }

      containerRef.current?.setAttribute(
        'data-die-rotation',
        `${currentMesh.rotation.x.toFixed(4)},${currentMesh.rotation.y.toFixed(4)},${currentMesh.rotation.z.toFixed(4)}`,
      )

      if (rendererRef.current && sceneRef.current && cameraRef.current) {
        rendererRef.current.render(sceneRef.current, cameraRef.current);
        const isIdleRotating = phaseRef.current === 'idle' && !isStable;
        if (rendererRef.current.domElement && meshRef.current && isStable && !isIdleRotating) {
          const { w, h } = viewportSizeRef.current;
          const { x, y } = getProjectedCenterOffsetPx(meshRef.current, cameraRef.current, w, h);
          const easedX = lerp(opticalOffsetRef.current.x, x, 0.12);
          const easedY = lerp(opticalOffsetRef.current.y, y, 0.12);
          opticalOffsetRef.current = { x: easedX, y: easedY };
          rendererRef.current.domElement.style.transform =
            `translate(calc(-50% + ${easedX.toFixed(2)}px), calc(-50% + ${easedY.toFixed(2)}px))`;
        }
      }

      animationFrameId = requestAnimationFrame(animate);
    };

    animate();

    return () => {
      if (animationFrameId !== null) {
        cancelAnimationFrame(animationFrameId);
      }
      document.removeEventListener('visibilitychange', handleVisibility)
      if (rendererRef.current?.domElement) {
        rendererRef.current.domElement.style.transform = 'translate(-50%, -50%)';
      }
    };
    // A new spin token or motion preference restarts the loop with fresh clocks.
  }, [freeze, lockMotion, isRolling, sides, spin, spinToken, reducedMotion, idlePaused])

  // A legitimate atlas rebuild creates a fresh, unrotated mesh, so the winning
  // orientation is reapplied when the face-art content signature changes. An
  // active authoritative spin owns the target until it has settled.
  useEffect(() => {
    if (!isRolling && meshRef.current && phaseRef.current !== 'spin') {
      if (spin != null && settledTokenRef.current === spin.token && value === spin.face) return
      // Keep d2 strictly binary and settle on an upright face after a flip.
      const nextRotation = getSettledFaceRotation(value, sides, numberNormalsRef.current)
      if (lockMotion) {
        meshRef.current.rotation.set(nextRotation.x, nextRotation.y, nextRotation.z)
        targetRotationRef.current = null
      } else {
        targetRotationRef.current = nextRotation
        phaseRef.current = 'target'
      }
    }
  }, [value, isRolling, sides, renderConfig, lockMotion, faceArtSignature, spin, spinToken])

  const winningFace = getWinningDiceFaceArt(faceArt, sides, value)

  return (
    <div
      ref={containerRef}
      className={`dice-3d${isRolling ? ' dice-3d-rolling' : ''}`}
      data-art-ready={faceArt !== null ? String(artReady) : undefined}
      data-settled-face={settledFace ?? undefined}
      data-settled-issue-id={settledFace != null ? String(settledIdentity?.issueId ?? '') : undefined}
      data-settled-thread-id={settledFace != null ? String(settledIdentity?.threadId ?? '') : undefined}
      data-settled-label={settledFace != null ? settledIdentity?.identityLabel ?? undefined : undefined}
      style={{ width: '100%', height: '100%', position: 'relative', pointerEvents: 'none' }}
    >
      {showArtFallback && (
        <div
          data-testid="dice-3d-fallback"
          data-die-face={winningFace.face}
          data-issue-id={winningFace.issueId ?? ''}
          className="dice-3d-fallback-surface"
        >
          {faceArt !== null && winningFace.state === 'art' && winningFace.coverUrl ? (
            <ImageWithLoading
              src={coverUrlForDisplay(winningFace.coverUrl, 'compact') ?? ''}
              alt=""
              loading="eager"
              className="dice-3d-fallback-art"
            />
          ) : (
            <span className="dice-3d-fallback-label">
              {faceArt !== null && winningFace.state === 'missing-art'
                ? `Die face ${winningFace.face}`
                : `Die face ${winningFace.face}`}
            </span>
          )}
          {faceArt !== null && (
            <span className="dice-3d-fallback-identity">
              {winningFace.identityLabel ?? `Face ${winningFace.face}`}
            </span>
          )}
        </div>
      )}
    </div>
  )
}
