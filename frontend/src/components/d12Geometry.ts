import * as THREE from 'three'
import { getUVForNumber, type DiceTextureAtlasInfo } from './diceComicAtlas'
import type { Vector3Tuple } from './diceGeometryPrimitives'

/**
 * Build the d12 mesh: twelve regular pentagons sharing the dodecahedron's
 * vertices. Each pentagon is wound counter-clockwise viewed from outside, so
 * its triangle-fan normals point outward and the art layer derives an
 * unmirrored frame from the same winding (#6046).
 */
export function createD12Geometry(atlasInfo: DiceTextureAtlasInfo): THREE.BufferGeometry {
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

  const faces = [ // CCW viewed from outside; UVs follow the same order.
    [0, 12, 14, 4, 8, 1],
    [0, 8, 10, 2, 16, 2],
    [0, 16, 17, 1, 12, 3],
    [8, 4, 18, 6, 10, 4],
    [2, 13, 3, 17, 16, 5],
    [1, 9, 5, 14, 12, 6],
    [4, 14, 5, 19, 18, 7],
    [1, 17, 3, 11, 9, 8],
    [2, 10, 6, 15, 13, 9],
    [6, 18, 19, 7, 15, 10],
    [3, 13, 15, 7, 11, 11],
    [5, 9, 11, 7, 19, 12]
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
