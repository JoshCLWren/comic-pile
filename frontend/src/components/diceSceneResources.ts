import * as THREE from 'three'

/** Resource construction is the boundary between the die and its drawing device. */
export const browserDiceResources = {
  renderer: () => new THREE.WebGLRenderer({ antialias: true, alpha: true }),
  camera: (aspect: number, fov: number) => new THREE.PerspectiveCamera(fov, aspect, 0.1, 1000),
  mesh: (geometry: THREE.BufferGeometry, material: THREE.MeshStandardMaterial) => new THREE.Mesh(geometry, material),
}
