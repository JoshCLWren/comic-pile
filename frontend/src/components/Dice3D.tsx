import { useRef, useEffect, useLayoutEffect, useState } from 'react'
import * as THREE from 'three'
import { addTriangle, clampHeroCameraDistance, normalize, type Vector2Tuple, type Vector3Tuple } from './diceGeometryPrimitives'
import { buildD10Faces } from './d10Geometry'
import { createD12Geometry } from './d12Geometry'
import { getDiceRenderConfigForSides, NIGHT_SHIFT_DIE_COLOR } from './diceRenderConfig'
import { DiceFallbackSurface } from './DiceFallbackSurface'
import { getWinningDiceFaceArt, resolveDiceFaceArt } from './diceFaceArt'
import { applyDiceCanvasSize, resolveDiceCanvasSize } from './diceCanvasSizing'
import { DiceArtLayer, buildFaceFramesForDie } from './diceArtLayer'
import type { FaceFrame } from './diceArtProjection'
import { getFocusedFace, getShowcaseOrder } from './diceShowcase'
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
import type { Dice3DProps, DiceRenderGlobalConfig, DiceSide } from './diceTypes'
import { isDiceSide } from './diceTypes'
import { createTextureAtlas } from './diceAtlas'
import { getProjectedCenterOffsetPx, lerp, type FaceRotation, type ProjectedOffset } from './diceProjection'
import {
  getIdleRotation,
  hashIdleSeed,
  SPIN_DURATION_MS,
  getSettledFaceRotation,
  prefersReducedMotionFallback,
  serializeDiceFaceArt,
  unwrapEulerNear,
  createThrowLaunch,
  getContinuousThrowRotation,
  getThrowSettleElapsed,
  type ActiveSpin,
  type DiceMotionPhase,
  type ThrowLaunch,
} from './diceMotion'

type QuadFace = [Vector3Tuple, Vector3Tuple, Vector3Tuple, Vector3Tuple]
type FaceProjection = { u: number; v: number }
type FaceBasis = { uAxis: Vector3Tuple; vAxis: Vector3Tuple }
type UVBounds = { uMin: number; uMax: number; vMin: number; vMax: number }
type NormalizedUvPoint = { uNorm: number; vNorm: number }
type TextureTileUv = { u0: number; v0: number; u1: number; v1: number }
type DiceTextureAtlas = DiceTextureAtlasInfo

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
  launchSeed = null,
  onSettled = null,
  reducedMotion,
  idlePaused = false,
  onPreviewFace = null,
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
  const artLayerRef = useRef<DiceArtLayer | null>(null)
  const artGenerationRef = useRef(0)
  const targetRotationRef = useRef<FaceRotation | null>(null)
  const faceFramesRef = useRef<ReadonlyMap<number, FaceFrame>>(new Map())
  const numberNormalsRef = useRef<NumberNormals | null>(null)
  const previousSidesRef = useRef<number>(sides)
  const opticalOffsetRef = useRef<ProjectedOffset>({ x: 0, y: 0 })
  const viewportSizeRef = useRef({ w: 200, h: 200 })
  const pixelRatioRef = useRef(1)
  const isRollingRef = useRef<boolean>(isRolling)
  const onRollCompleteRef = useRef<(() => void) | null>(onRollComplete)
  const onSettledRef = useRef<((token: number, face: number) => void) | null>(onSettled)
  const faceArtRef = useRef(faceArt)
  const valueRef = useRef(value)
  const cameraDistanceRef = useRef(cameraDistance)
  const phaseRef = useRef<DiceMotionPhase>('idle')
  const lastFrameAtRef = useRef<number | null>(null)
  const showcaseOrderRef = useRef<number[]>([])
  const previewFaceRef = useRef<number | null>(null)
  const onPreviewFaceRef = useRef(onPreviewFace)
  onPreviewFaceRef.current = onPreviewFace
  const tumbleElapsedRef = useRef(0)
  // Pose and clock of the current idle rotation; cleared whenever another phase moves the die (#7233).
  const idleMotionRef = useRef<{ base: FaceRotation; elapsed: number; seed: number } | null>(null)
  const idleSeedRef = useRef(0)
  // Continuous throw state (#7234): starts at activation with the seeded
  // angular velocity, then steers the same in-flight throw to the target when
  // the authoritative spin command arrives.
  const throwRef = useRef<{
    launch: ThrowLaunch
    startedAt: number | null
    from: FaceRotation
    target: FaceRotation | null
    targetArrivedAt: number | null
  } | null>(null)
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
  valueRef.current = value;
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
    camera.position.set(0, 0, clampHeroCameraDistance(cameraDistanceRef.current));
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

    // Pin the GL viewport to the floored drawing buffer: at fractional DPRs
    // Three's rounded viewport can exceed the buffer by a pixel (#7129).
    const initialSize = resolveDiceCanvasSize(w, h, window.devicePixelRatio);
    pixelRatioRef.current = initialSize.pixelRatio;
    applyDiceCanvasSize(renderer, initialSize);
    renderer.setClearColor(0x000000, 0);
    rendererRef.current = renderer;

    const applySize = () => {
      const nextW = container.clientWidth;
      const nextH = container.clientHeight;
      if (!nextW || !nextH) return;
      // Re-resolve the pixel ratio on resize (zoom / display moves change it
      // alongside the CSS size) so the buffer and viewport stay pinned together.
      const size = resolveDiceCanvasSize(nextW, nextH, window.devicePixelRatio);
      const { w: currentW, h: currentH } = viewportSizeRef.current;
      if (currentW === size.cssWidth && currentH === size.cssHeight && pixelRatioRef.current === size.pixelRatio) return;
      viewportSizeRef.current = { w: size.cssWidth, h: size.cssHeight };
      pixelRatioRef.current = size.pixelRatio;
      camera.aspect = size.cssWidth / size.cssHeight;
      camera.updateProjectionMatrix();
      applyDiceCanvasSize(renderer, size);
      artLayerRef.current?.syncBox(size.cssWidth, size.cssHeight, '');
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

    // Cover art lives in a DOM layer over the canvas (#6104): plain image
    // elements projected with CSS matrix3d, never WebGL textures.
    const artLayer = new DiceArtLayer(container);
    artLayer.syncBox(w, h, canvas.style.transform);
    artLayerRef.current = artLayer;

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
      artLayer.dispose();
      artLayerRef.current = null;
      if (container && renderer.domElement && renderer.domElement.parentNode) {
        renderer.domElement.parentNode.removeChild(renderer.domElement);
      }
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
  // Warm denomination switches ease the framing instead of snapping it; the
  // mesh rebuild below preserves its pose so geometry and mapping commit together.
  useEffect(() => {
    const camera = cameraRef.current
    if (!camera || reducedMotion || lockMotion) {
      camera?.position.set(0, 0, clampHeroCameraDistance(cameraDistance))
      camera?.updateProjectionMatrix()
    }
  }, [cameraDistance, lockMotion, reducedMotion])

  useEffect(() => {
    if (!sceneRef.current) return;

    // Carry the presented pose across an atlas/denomination rebuild: a fresh
    // geometry must not teleport the die back to its unrotated origin.
    const carriedRotation = meshRef.current
      ? { x: meshRef.current.rotation.x, y: meshRef.current.rotation.y, z: meshRef.current.rotation.z }
      : null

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
    const geometry = buildGeometry(sides, atlasInfo);
    numberNormalsRef.current = buildNumberNormals(geometry, atlasInfo.cols, atlasInfo.rows)
    showcaseOrderRef.current = getShowcaseOrder(currentFaceArt, sides, numberNormalsRef.current)
    // A warm switch restarts idle motion from the carried pose (#6965/#7233);
    // an in-flight target toward the old solid must not survive the new mapping.
    idleMotionRef.current = null; targetRotationRef.current = null
    idleSeedRef.current = hashIdleSeed(`${sides}:${serializeDiceFaceArt(currentFaceArt)}`)
    previewFaceRef.current = null
    const artGeneration = ++artGenerationRef.current
    setArtReady(false)
    const artLayer = artLayerRef.current
    faceFramesRef.current = currentFaceArt !== null ? buildFaceFramesForDie(geometry, atlasInfo.cols, atlasInfo.rows, sides) : new Map()
    if (artLayer && currentFaceArt !== null) {
      artLayer.setWinningFace(sides === 2 ? (valueRef.current === 2 ? 2 : 1) : valueRef.current)
      void artLayer
        .setFaces(faceFramesRef.current, resolveDiceFaceArt(currentFaceArt, sides), sides)
        .then(() => {
          if (artGenerationRef.current === artGeneration) setArtReady(true)
        })
    } else {
      artLayer?.setFaces(new Map(), [], sides)
      if (currentFaceArt !== null) setArtReady(true)
    }
    const material = new THREE.MeshStandardMaterial({
      map: atlasInfo.texture,
      // Exact provider artwork must not be tinted by the numeral-era die role.
      color: currentFaceArt === null ? color : 0xffffff,
      metalness: sides === 2 ? 0.65 : 0.15,
      roughness: sides === 2 ? 0.25 : 0.4
    });

    const mesh = new THREE.Mesh(geometry, material);
    mesh.castShadow = true;
    if (carriedRotation && !lockMotion) {
      mesh.rotation.set(carriedRotation.x, carriedRotation.y, carriedRotation.z)
    }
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
    const startThrow = (seed: number, target: FaceRotation | null) => {
      if (!mesh) return
      throwRef.current = {
        launch: createThrowLaunch(seed, 0), // startedAt set on first animation frame
        startedAt: null,
        from: { x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z },
        target,
        targetArrivedAt: null,
      }
    }
    if (spin != null && settledTokenRef.current !== spin.token && mesh) {
      // Authoritative spin command. If a seeded throw is already in flight from
      // activation, attach the target to it instead of restarting the throw.
      const target = getSettledFaceRotation(spin.face, sides, numberNormalsRef.current, faceFramesRef.current)
      const spinSeed = spin.launchSeed ?? null
      const existing = throwRef.current
      const sameCommand = spinRef.current?.token === spin.token
      if (existing != null && sameCommand) {
        // Effect re-ran for the same command (e.g. idlePaused changed): keep the clock.
      } else if (existing != null && existing.target == null && (spinSeed == null || existing.launch.seed === spinSeed)) {
        existing.target = target
        existing.targetArrivedAt = null
      } else {
        startThrow(spinSeed ?? 0, target)
      }
      spinRef.current = {
        token: spin.token,
        face: spin.face,
        startedAt: null,
        from: throwRef.current?.from ?? { x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z },
        identity: {
          issueId: spin.issueId,
          threadId: spin.threadId,
          identityLabel: spin.identityLabel,
        },
      }
      setSettledFace(null)
      setSettledIdentity(null)
      setPhase('throw')

      // Reduced motion: settle immediately without waiting for animation frames (#6046).
      if (reducedMotionRef.current && mesh) {
        mesh.rotation.set(target.x, target.y, target.z)
        settledTokenRef.current = spin.token
        throwRef.current = null
        spinRef.current = null
        setSettledFace(spin.face)
        setSettledIdentity({
          issueId: spin.issueId,
          threadId: spin.threadId,
          identityLabel: spin.identityLabel,
        })
        setPhase('settled')
        const onSettle = onSettledRef.current
        if (onSettle) onSettle(spin.token, spin.face)
      }
    } else if (spin == null && isRolling && launchSeed != null && mesh) {
      // Start the seeded continuous throw immediately at activation (#7234).
      const existing = throwRef.current
      if (existing == null || existing.launch.seed !== launchSeed || existing.target != null) {
        startThrow(launchSeed, null)
        settledTokenRef.current = null
        setSettledFace(null)
        setSettledIdentity(null)
      }
      setPhase('throw')
    } else if (spin == null && isRolling) {
      // Legacy path without a launch seed: keep the die tumbling while awaiting a result.
      throwRef.current = null
      setPhase('tumble')
    } else if (spin == null && settledTokenRef.current === null) {
      throwRef.current = null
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
      const frameElapsedMs = previous == null ? 16 : Math.max(0, timestamp - previous)
      lastFrameAtRef.current = timestamp
      const reduced = reducedMotionRef.current
      let isStable = false

      // Ease the hero camera to a new denomination's framing; the initial
      // mount already set the exact distance, so this only affects switches (#6965).
      const camera = cameraRef.current
      if (camera && !reduced && !lockMotion) {
        camera.position.z = lerp(camera.position.z, clampHeroCameraDistance(cameraDistanceRef.current), 0.12)
      }

      if (lockMotion) {
        if (targetRotationRef.current) {
          const { x, y, z } = targetRotationRef.current;
          currentMesh.rotation.set(x, y, z);
          targetRotationRef.current = null;
        }
        setPhase('settled')
        isStable = true;
      } else if (phaseRef.current === 'throw' && throwRef.current) {
        // Continuous throw: starts at activation with the seeded angular
        // velocity, then steers the same in-flight throw to the target (#7234).
        const activeThrow = throwRef.current
        if (activeThrow.startedAt == null) {
          activeThrow.startedAt = timestamp
          activeThrow.launch = createThrowLaunch(activeThrow.launch.seed, timestamp)
        }
        const elapsed = timestamp - activeThrow.startedAt
        if (activeThrow.target == null) {
          if (!reduced) {
            const pose = getContinuousThrowRotation(
              elapsed,
              activeThrow.launch,
              activeThrow.from,
              null,
              sides,
              SPIN_DURATION_MS,
            )
            currentMesh.rotation.set(pose.x, pose.y, pose.z)
          }
        } else {
          if (activeThrow.targetArrivedAt == null) activeThrow.targetArrivedAt = elapsed
          const arrivedAt = activeThrow.targetArrivedAt
          const settleAt = getThrowSettleElapsed(arrivedAt, SPIN_DURATION_MS)
          if (elapsed >= settleAt) {
            const target = activeThrow.target
            currentMesh.rotation.set(target.x, target.y, target.z)
            const activeSpin = spinRef.current
            if (activeSpin) {
              settledTokenRef.current = activeSpin.token
              setSettledFace(activeSpin.face)
              setSettledIdentity(activeSpin.identity)
              const onSettle = onSettledRef.current
              if (onSettle) onSettle(activeSpin.token, activeSpin.face)
            }
            throwRef.current = null
            spinRef.current = null
            setPhase('settled')
            isStable = true
          } else {
            const pose = getContinuousThrowRotation(
              elapsed,
              activeThrow.launch,
              activeThrow.from,
              activeThrow.target,
              sides,
              SPIN_DURATION_MS,
              arrivedAt,
            )
            currentMesh.rotation.set(pose.x, pose.y, pose.z)
          }
        }
      } else if (phaseRef.current === 'settled') {
        // The winning face stays presented; no winner keeps spinning (#6046).
        isStable = true;
      } else if (phaseRef.current === 'tumble' && !hiddenRef.current) {
        // Legacy rolling path (isRolling=true, no spin command): keep the die in
        // continuous motion while awaiting an authoritative result.
        const deltaMs = Math.min(60, frameElapsedMs)
        tumbleElapsedRef.current += deltaMs
        const ramp = reduced ? 0.4 : Math.min(1, 0.35 + tumbleElapsedRef.current / 320)
        currentMesh.rotation.x += deltaMs * (sides === 2 ? 0.008 : 0.004) * ramp
        if (sides !== 2) {
          currentMesh.rotation.y += deltaMs * 0.006 * ramp
          currentMesh.rotation.z += deltaMs * 0.0035 * ramp
        }
      } else if (targetRotationRef.current && !hiddenRef.current) {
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
        idleMotionRef.current = null
        isStable = true;
      } else {
        setPhase('idle')
        // Continuous seeded rotation from the presented pose: no dwell, no upright
        // targets, no fixed repeating tour. Every occupied face is exposed over
        // time and the d2 flips continuously (#7233).
        const { x, y, z } = currentMesh.rotation
        const motion = idleMotionRef.current ?? (idleMotionRef.current = { base: { x, y, z }, elapsed: 0, seed: idleSeedRef.current })
        motion.elapsed += frameElapsedMs
        const raw = getIdleRotation(motion.elapsed, sides, motion.base, motion.seed)
        const pose = unwrapEulerNear(raw, { x, y, z })
        currentMesh.rotation.set(pose.x, pose.y, pose.z)
      }
      if (phaseRef.current !== 'idle') { idleMotionRef.current = null }

      if (onPreviewFaceRef.current && !isRollingRef.current && phaseRef.current !== 'spin' && phaseRef.current !== 'throw' && phaseRef.current !== 'tumble') {
        const focused = getFocusedFace(showcaseOrderRef.current, sides, numberNormalsRef.current, currentMesh.rotation)
        if (focused !== previewFaceRef.current) {
          previewFaceRef.current = focused
          if (focused != null) containerRef.current?.setAttribute('data-showcase-face', String(focused))
          onPreviewFaceRef.current(focused)
        }
      }

      containerRef.current?.setAttribute(
        'data-die-rotation',
        `${currentMesh.rotation.x.toFixed(4)},${currentMesh.rotation.y.toFixed(4)},${currentMesh.rotation.z.toFixed(4)}`,
      )

      if (rendererRef.current && sceneRef.current && cameraRef.current) {
        rendererRef.current.render(sceneRef.current, cameraRef.current);
        // Winner-only art stays hidden while the die tumbles/throws to its winner.
        artLayerRef.current?.setHidden(phaseRef.current === 'throw' || phaseRef.current === 'spin' || phaseRef.current === 'tumble');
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
        // The art layer rides the same optical-centring transform as the canvas
        // and is re-projected from the freshly rendered mesh pose every frame.
        const { w, h } = viewportSizeRef.current;
        artLayerRef.current?.syncBox(w, h, rendererRef.current.domElement.style.transform);
        artLayerRef.current?.update(currentMesh, cameraRef.current, w, h);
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
    // A new spin token, launch seed or motion preference restarts the loop with fresh clocks.
  }, [freeze, lockMotion, isRolling, sides, spin, spinToken, launchSeed, reducedMotion, idlePaused])

  // A legitimate atlas rebuild creates a fresh, unrotated mesh, so the winning
  // orientation is reapplied when the face-art content signature changes. An
  // active authoritative spin owns the target until it has settled.
  useEffect(() => {
    artLayerRef.current?.setWinningFace(sides === 2 ? (value === 2 ? 2 : 1) : value)
    // An unsettled spin command owns the die's orientation. Once it settles,
    // keep the commanded presentation while the offer is on screen; an atlas
    // rebuild or a changed value must still be able to reapply the face.
    if (spin != null && settledTokenRef.current !== spin.token) return
    if (spin != null && settledTokenRef.current === spin.token && value === spin.face) return
    if (!isRolling && meshRef.current) {
      // Keep d2 strictly binary and settle on an upright face after a flip.
      const nextRotation = getSettledFaceRotation(value, sides, numberNormalsRef.current, faceFramesRef.current)
      if (lockMotion) {
        meshRef.current.rotation.set(nextRotation.x, nextRotation.y, nextRotation.z)
        targetRotationRef.current = null
        const onComplete = onRollCompleteRef.current
        if (onComplete) onComplete()
      } else {
        targetRotationRef.current = nextRotation
        phaseRef.current = 'target'
      }
    }
  }, [value, isRolling, sides, renderConfig, lockMotion, faceArtSignature, spin, spinToken])

  // The spin command owns the settled presentation only while its offer is on
  // screen. When the page clears it (Rate closed, pending offer cancelled), the
  // die must resume the idle showcase instead of freezing on the old winner.
  useEffect(() => {
    if (spin != null || isRolling) return
    if (settledTokenRef.current == null && phaseRef.current !== 'settled') return
    settledTokenRef.current = null
    spinRef.current = null
    throwRef.current = null
    targetRotationRef.current = null
    setSettledFace(null)
    setSettledIdentity(null)
    phaseRef.current = 'idle'
    containerRef.current?.setAttribute('data-motion', 'idle')
  }, [spin, spinToken, isRolling])

  const winningFace = getWinningDiceFaceArt(faceArt, sides, value)
  // Hold the die back until its cover art has resolved: the numeral atlas is a
  // fallback, not a loading state (#6177 follow-up). A failed image still
  // resolves the layer, so the atlas appears instead of an endless spinner.
  const loadingArt = faceArt !== null && !artReady && !showArtFallback

  return (
    <div
      ref={containerRef}
      className={`dice-3d${isRolling ? ' dice-3d-rolling' : ''}${loadingArt ? ' dice-3d-loading' : ''}`}
      data-art-ready={faceArt !== null ? String(artReady) : undefined}
      data-art-loading={loadingArt ? 'true' : undefined}
      data-settled-face={settledFace ?? undefined}
      data-settled-issue-id={settledFace != null ? String(settledIdentity?.issueId ?? '') : undefined}
      data-settled-thread-id={settledFace != null ? String(settledIdentity?.threadId ?? '') : undefined}
      data-settled-label={settledFace != null ? settledIdentity?.identityLabel ?? undefined : undefined}
      style={{ width: '100%', height: '100%', position: 'relative', pointerEvents: 'none' }}
    >
      {loadingArt && (
        <div className="dice-3d-loading-spinner" data-testid="dice-art-loading" role="status" aria-live="polite">
          <span className="dice-3d-loading-spinner-ring motion-reduce:animate-none" aria-hidden="true" />
          <span className="sr-only">Loading die artwork</span>
        </div>
      )}
      {showArtFallback && <DiceFallbackSurface faceArt={faceArt} winningFace={winningFace} />}
    </div>
  )
}
