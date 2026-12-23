import * as THREE from 'three'
import { addTriangle, normalize, type Vector2Tuple, type Vector3Tuple } from './diceGeometryPrimitives'
import { createD10Geometry } from './d10Geometry'
import { createD12Geometry } from './d12Geometry'
import { createD30Geometry, createD50Geometry, createD100Geometry, getUVForNumber, getNumberFromUv, type DiceAtlasLayout } from './diceUv'
import { buildFaceFrames, orientFaceArtFrame, type MeshFace } from './diceArtProjection'

function createD4Geometry(atlasInfo: DiceAtlasLayout): THREE.BufferGeometry {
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
    // Counterclockwise from the exterior, in the same order as the UV triangle.
    [0, 1, 2, 1],
    [0, 3, 1, 2],
    [0, 2, 3, 3],
    [1, 3, 2, 4]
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
function createD2Geometry(atlasInfo: DiceAtlasLayout): THREE.BufferGeometry {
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

function createD6Geometry(atlasInfo: DiceAtlasLayout, unitRadius = false): THREE.BufferGeometry {
  const { cols, rows, uvInset } = atlasInfo;
  const verts: number[] = []
  const uvs: number[] = []
  const inds: number[] = []
  // Hero projection uses a unit circumradius; keep the legacy non-hero cube.
  const s = unitRadius ? 1 / Math.sqrt(3) : 0.9;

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

function createD8Geometry(atlasInfo: DiceAtlasLayout): THREE.BufferGeometry {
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

function createD20Geometry(atlasInfo: DiceAtlasLayout): THREE.BufferGeometry {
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

function buildGeometry(sides: number, atlasInfo: DiceAtlasLayout): THREE.BufferGeometry {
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

/** Reduce a built die geometry to per-face plane frames for the art layer. */
export function buildFaceFramesForDie(
  geometry: THREE.BufferGeometry,
  cols: number,
  rows: number,
  sides: number,
): Map<number, MeshFace> {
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
  for (const [face, frame] of frames) {
    // A four-sided die rests with a point up, so its art stands on the broad edge.
    const oriented = sides === 4 ? frame : orientFaceArtFrame(frame)
    if (oriented !== frame) frames.set(face, { ...frame, ...oriented, turned: true })
  }
  return frames
}

/** Build once, before painting. All artwork and the renderer share this mesh. */
export function buildDieSurface(sides: number, layout: DiceAtlasLayout, hero = false) {
  const geometry = hero && sides === 6 ? createD6Geometry(layout, true) : buildGeometry(sides, layout)
  const frames = buildFaceFramesForDie(geometry, layout.cols, layout.rows, sides)
  return { geometry, frames }
}
