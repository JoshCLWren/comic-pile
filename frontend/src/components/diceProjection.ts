import * as THREE from 'three'
import type { NumberNormals } from './diceComicAtlas'

export type FaceRotation = { x: number; y: number; z: number }
export type ProjectedOffset = { x: number; y: number }

/**
 * Members three.js r170 provides at runtime but the repository's minimal THREE
 * declarations omit. They describe the real objects; no behavior is added.
 */
interface WorldMatrixMesh extends THREE.Mesh {
  updateWorldMatrix(updateParents: boolean, updateChildren: boolean): void
}

interface ProjectableVector extends THREE.Vector3 {
  applyMatrix4(matrix: { elements: number[] }): THREE.Vector3
}

export function lerp(start: number, end: number, alpha: number): number {
  return start + (end - start) * alpha;
}

/** Orientation that turns a face normal toward the camera. */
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

/** Screen-space offset that visually centers the die's projected bounds. */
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

/**
 * Screen-space offset that centres the projected *solid* (its real vertices),
 * not the world-axis box around it. The axis box is a loose proxy while the die
 * rotates: its corners swing far outside the silhouette. Use after projection to align the idle
 * image with the fixed stage centre, never as feedback into the camera.
 */
export function getProjectedSolidOffsetPx(
  mesh: THREE.Mesh,
  camera: THREE.PerspectiveCamera,
  width: number,
  height: number,
): ProjectedOffset {
  try {
    const position = mesh.geometry?.getAttribute('position')
    if (!position || position.count === 0) return { x: 0, y: 0 }
    // SAFETY: three.js Mesh always implements updateWorldMatrix; the local THREE
    // declarations omit it, so this narrows to the real r170 surface.
    const worldMesh = mesh as WorldMatrixMesh
    worldMesh.updateWorldMatrix(true, false)
    // SAFETY: three.js Vector3 always implements applyMatrix4; the local THREE
    // declarations omit it, so this narrows to the real r170 surface.
    const vertex = new THREE.Vector3() as ProjectableVector
    let minX = Infinity
    let maxX = -Infinity
    let minY = Infinity
    let maxY = -Infinity
    for (let index = 0; index < position.count; index += 1) {
      vertex
        .set(position.getX(index), position.getY(index), position.getZ(index))
        .applyMatrix4(mesh.matrixWorld)
        .project(camera)
      if (!Number.isFinite(vertex.x) || !Number.isFinite(vertex.y)) continue
      minX = Math.min(minX, vertex.x)
      maxX = Math.max(maxX, vertex.x)
      minY = Math.min(minY, vertex.y)
      maxY = Math.max(maxY, vertex.y)
    }
    if (maxX < minX || maxY < minY) return { x: 0, y: 0 }

    const maxOffset = Math.min(width, height) * 0.18
    return {
      x: THREE.MathUtils.clamp(-((minX + maxX) * 0.5) * (width * 0.5), -maxOffset, maxOffset),
      y: THREE.MathUtils.clamp((minY + maxY) * 0.5 * (height * 0.5), -maxOffset, maxOffset),
    }
  } catch {
    return { x: 0, y: 0 }
  }
}
