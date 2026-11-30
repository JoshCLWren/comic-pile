import { useRef, useEffect, useLayoutEffect, useState } from 'react'
import * as THREE from 'three'
import { getDiceRenderConfigForSides, NIGHT_SHIFT_DIE_COLOR } from './diceRenderConfig'
import ImageWithLoading from './ImageWithLoading'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import { getWinningDiceFaceArt } from './diceFaceArt'
import {
  buildNumberNormals,
  createComicTextureAtlas,
  type NumberNormals,
} from './diceComicAtlas'
import type {
  Dice3DProps,
  DiceFaceArt,
  DiceSide,
  DiceSpinCommand,
} from './diceTypes'
import { isDiceSide } from './diceTypes'
import { isFunction, isWindowDefined } from '../utils/runtimeChecks'

import { createTextureAtlas } from './diceNumberGeometry'
import { buildGeometry, getFaceRotation, getProjectedCenterOffsetPx } from './dicePolyhedronGeometry'
import type { DiceTextureAtlas, FaceRotation, ProjectedOffset } from './diceNumberGeometry'

// Tests import these helpers from the renderer module; keep that surface.
export { getFaceRotation, getProjectedCenterOffsetPx } from './dicePolyhedronGeometry'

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

