import * as THREE from 'three'

type Vector3Tuple = [number, number, number]
type TextureTileUv = { u0: number; v0: number; u1: number; v1: number }

export type NumberNormals = Map<number, THREE.Vector3>

export interface DiceAtlasLayout {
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


function createQuadSphereGeometry(
  sides: number,
  latBands: number,
  lonSegs: number,
  atlasInfo: DiceAtlasLayout,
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

export function createD30Geometry(atlasInfo: DiceAtlasLayout): THREE.BufferGeometry {
  return createQuadSphereGeometry(30, 3, 10, atlasInfo)
}

export function createD50Geometry(atlasInfo: DiceAtlasLayout): THREE.BufferGeometry {
  return createQuadSphereGeometry(50, 5, 10, atlasInfo)
}

export function createD100Geometry(atlasInfo: DiceAtlasLayout): THREE.BufferGeometry {
  return createQuadSphereGeometry(100, 10, 10, atlasInfo)
}


export function getNumberFromUv(u: number, v: number, cols: number, rows: number): number {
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
