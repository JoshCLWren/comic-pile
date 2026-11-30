import * as THREE from 'three'
import { buildD10Faces } from './d10Geometry'
import {
  createD30Geometry,
  createD50Geometry,
  createD100Geometry,
  getUVForNumber,
} from './diceComicAtlas'
import type { NumberNormals } from './diceComicAtlas'
import {
  addTriangle,
  createD2Geometry,
  createD4Geometry,
  createD6Geometry,
  createD8Geometry,
  normalize,
} from './diceNumberGeometry'
import type {
  DiceTextureAtlas,
  FaceBasis,
  FaceProjection,
  FaceRotation,
  NormalizedUvPoint,
  ProjectedOffset,
  QuadFace,
  TextureTileUv,
  UVBounds,
  Vector2Tuple,
  Vector3Tuple,
} from './diceNumberGeometry'

/**
 * Large-solid geometry (D10/D12/D20), face orientation and projection.
 * Split from the renderer for the file-size ratchet; behavior is verbatim.
 */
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

export function buildGeometry(sides: number, atlasInfo: DiceTextureAtlas): THREE.BufferGeometry {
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
