import { advanceIdleHover } from './diceIdleHover'
import { useRef, useEffect, useLayoutEffect, useState } from 'react'
import * as THREE from 'three'
import { clampHeroCameraDistance } from './diceGeometryPrimitives'
import { getDiceRenderConfigForSides, NIGHT_SHIFT_DIE_COLOR } from './diceRenderConfig'
import { DiceFallbackSurface } from './DiceFallbackSurface'
import { getWinningDiceFaceArt, resolveDiceFaceArt } from './diceFaceArt'
import { applyDiceCanvasSize, resolveDiceCanvasSize } from './diceCanvasSizing'
import { renderThrowContactShadow } from './diceThrowContactShadow'
import { fitThrowContactFloor, keepThrowPoseInStage } from './diceThrowFloor'
import { DiceArtLayer } from './diceArtLayer'
import type { FaceFrame } from './diceArtProjection'
import { getFocusedFace, getShowcaseOrder } from './diceShowcase'
import {
  buildNumberNormals,
  createComicTextureAtlas,
  type NumberNormals,
} from './diceComicAtlas'
import type { Dice3DProps, DiceLaunchContext, DiceSide } from './diceTypes'
import { isDiceSide } from './diceTypes'
import { createTextureAtlas } from './diceAtlas'
import { getProjectedCenterOffsetPx, getProjectedSolidOffsetPx, lerp, type FaceRotation, type ProjectedOffset } from './diceProjection'
import {
  getIdleRotation,
  hashIdleSeed,
  SPIN_DURATION_MS,
  getSettledFaceRotation,
  prefersReducedMotionFallback,
  serializeDiceFaceArt,
  unwrapEulerNear,
  type ActiveSpin,
  type DiceMotionPhase,
} from './diceMotion'
import {
  createThrowLanding,
  eulerFromQuaternion,
  getThrowInitialVelocity,
  getThrowTumbleAngularAcceleration,
  getThrowTumbleAngularVelocity,
  getThrowTumbleQuaternion,
  quaternionFromEuler,
  resolveThrowLandingDuration,
  sampleThrowLandingQuaternion,
  type Quaternion,
  type RotationVector,
  type ThrowLandingPlan,
} from './diceThrowMotion'
import {
  computeThrowSpatialBounds,
  createThrowSpatialLanding,
  getThrowTumbleSpatialPosition,
  getThrowTumbleSpatialVelocity,
  sampleThrowSpatialLanding,
  impactAngularTime,
  THROW_CONTACT_PROGRESS,
  type ThrowSpatialBounds,
  type ThrowSpatialPlan,
} from './diceThrowSpatial'
import { isPendingAfterBudget } from './diceThrowPending'
import { browserDiceResources } from './diceSceneResources'
const FRAME_FALLBACK_MS = 16

interface TumbleState {
  base: Quaternion
  launch: DiceLaunchContext | null
  initialVelocity: RotationVector
  startedAt: number | null
  home: RotationVector
  bounds: ThrowSpatialBounds
}

interface LandingState {
  token: number
  face: number
  identity: ActiveSpin['identity']
  plan: ThrowLandingPlan | null
  startedAt: number | null
  home: RotationVector
  bounds: ThrowSpatialBounds | null
  spatialPlan: ThrowSpatialPlan | null
}

function resolveGeometryRadius(geometry: THREE.BufferGeometry | undefined): number {
  if (!geometry) return 1
  geometry.computeBoundingSphere()
  const radius = geometry.boundingSphere?.radius ?? 0
  return Number.isFinite(radius) && radius > 0 ? radius : 1
}

function restPositionOf(mesh: THREE.Mesh | null): RotationVector {
  if (!mesh) return { x: 0, y: 0, z: 0 }
  return { x: mesh.position.x, y: mesh.position.y, z: mesh.position.z }
}

/**
 * Keep the idle die's projected bounds centred in the renderer viewport.
 *
 * The settled presentation applies this optically by translating the canvas,
 * but the idle tour rotates the mesh about its rest origin, so on short phone
 * canvases the projected solid drifts toward the bottom edge and can clip
 * (#6045). Correct the projection through the camera instead: the mesh's rest
 * position and the throw's contact floor stay untouched.
 */
function frameIdleInStage(
  mesh: THREE.Mesh,
  camera: THREE.PerspectiveCamera,
  viewport: { w: number; h: number },
): void {
  const offset = getProjectedSolidOffsetPx(mesh, camera, viewport.w, viewport.h)
  if (!Number.isFinite(offset.y)) return
  const distance = Math.max(0.001, camera.position.z - mesh.position.z)
  // SAFETY: three.js PerspectiveCamera always exposes fov; the local THREE
  // declarations omit it, so this narrows to the real r170 surface.
  const fov = (camera as THREE.PerspectiveCamera & { fov: number }).fov
  const worldPerPixel = (2 * Math.tan((fov * Math.PI) / 360) * distance) / Math.max(1, viewport.h)
  // Ease toward the centred projection; the measured bounds feed back next frame.
  camera.position.y += offset.y * worldPerPixel * 0.25
}

export default function Dice3D({
  resources = browserDiceResources, sides = 6,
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
  launch = null,
  onSettled = null,
  reducedMotion,
  idlePaused = false,
  idlePointer,
  onPreviewFace = null,
}: Dice3DProps & { resources?: typeof browserDiceResources }) {
  const [showArtFallback, setShowArtFallback] = useState(false)
  const [artReady, setArtReady] = useState(false)
  const [settledFace, setSettledFace] = useState<number | null>(null)
  const [settledIdentity, setSettledIdentity] = useState<ActiveSpin['identity'] | null>(null)
  const containerRef = useRef<HTMLDivElement | null>(null)
  const contactShadowRef = useRef<HTMLDivElement | null>(null)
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
  // Pose and clock of the current idle rotation; cleared whenever another phase moves the die (#7233).
  const idleMotionRef = useRef<{ base: FaceRotation; elapsed: number; seed: number } | null>(null)
  const idleSeedRef = useRef(0)
  const tumbleRef = useRef<TumbleState | null>(null)
  const landingRef = useRef<LandingState | null>(null)
  const launchRef = useRef<DiceLaunchContext | null>(null)
  const restPositionRef = useRef<RotationVector>({ x: 0, y: 0, z: 0 })
  const settledTokenRef = useRef<number | null>(null)
  const hiddenRef = useRef(false)
  const idleHoverRef = useRef({ progress: 0, x: 0, y: 0 })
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
  launchRef.current = launch ?? spin?.launch ?? null;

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

    const camera = resources.camera(w / h);
    camera.position.set(0, 0, clampHeroCameraDistance(cameraDistanceRef.current));
    cameraRef.current = camera;

    let renderer: THREE.WebGLRenderer;
    try {
      renderer = resources.renderer();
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
  }, [resources]);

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
    const carriedPosition = meshRef.current ? restPositionOf(meshRef.current) : null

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
    const atlasInfo = currentFaceArt === null
      ? createTextureAtlas(sides, resolvedConfig)
      : createComicTextureAtlas(sides, resolvedConfig, currentFaceArt);
    const { geometry } = atlasInfo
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
    faceFramesRef.current = currentFaceArt !== null ? atlasInfo.frames : new Map()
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

    const mesh = resources.mesh(geometry, material);
    mesh.castShadow = true;
    if (carriedRotation && !lockMotion) {
      mesh.rotation.set(carriedRotation.x, carriedRotation.y, carriedRotation.z)
    }
    if (carriedPosition && !lockMotion) {
      mesh.position.set(carriedPosition.x, carriedPosition.y, carriedPosition.z)
    }
    if (!tumbleRef.current && !landingRef.current) {
      restPositionRef.current = restPositionOf(mesh)
    }
    sceneRef.current.add(mesh);
    meshRef.current = mesh;

    previousSidesRef.current = sides;
  }, [resources, sides, color, renderConfig, faceArtSignature]);

  useEffect(() => {
    if (!rendererRef.current) return;

    let animationFrameId: number | null = null
    const contactShadowEl = contactShadowRef.current
    lastFrameAtRef.current = null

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

    const boundsFor = (meshInstance: THREE.Mesh): ThrowSpatialBounds => computeThrowSpatialBounds(
      resolveGeometryRadius(meshInstance.geometry),
      clampHeroCameraDistance(cameraDistanceRef.current),
      viewportSizeRef.current.w / Math.max(1, viewportSizeRef.current.h),
    )

    const beginTumble = (meshInstance: THREE.Mesh): TumbleState => ({
      base: quaternionFromEuler({
        x: meshInstance.rotation.x,
        y: meshInstance.rotation.y,
        z: meshInstance.rotation.z,
      }),
      launch: launchRef.current,
      initialVelocity: getThrowInitialVelocity(sides, launchRef.current),
      startedAt: null,
      home: restPositionOf(meshInstance),
      bounds: boundsFor(meshInstance),
    })

    const mesh = meshRef.current
    if (spin != null && settledTokenRef.current !== spin.token && mesh) {
      if (landingRef.current?.token !== spin.token) {
        landingRef.current = {
          token: spin.token,
          face: spin.face,
          plan: null,
          startedAt: null,
          identity: {
            issueId: spin.issueId,
            threadId: spin.threadId,
            identityLabel: spin.identityLabel,
          },
          home: tumbleRef.current?.home ?? restPositionRef.current,
          bounds: tumbleRef.current?.bounds ?? boundsFor(mesh),
          spatialPlan: null,
        }
        setSettledFace(null)
        setSettledIdentity(null)
      }
      setPhase('spin')
    } else if (spin == null && isRolling) {
      if (mesh && !tumbleRef.current && !landingRef.current) {
        tumbleRef.current = beginTumble(mesh)
      }
      // Reduced motion gets a still, clearly pending die instead of the tumble (#7413).
      setPhase(reducedMotionRef.current ? 'pending' : 'tumble')
    } else if (spin == null && settledTokenRef.current === null) {
      if (!isRolling) {
        tumbleRef.current = null
        landingRef.current = null
        if (mesh) {
          mesh.position.set(
            restPositionRef.current.x, restPositionRef.current.y, restPositionRef.current.z,
          )
        }
      }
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
      const contactShadow = contactShadowRef.current
      if (contactShadow) contactShadow.hidden = true
      let isStable = false
      let settleCallback: (() => void) | null = null

      // Ease the hero camera to a new denomination's framing; the initial
      // mount already set the exact distance, so this only affects switches (#6965).
      const camera = cameraRef.current
      // The idle framing offset is presentation-only; every other phase keeps
      // the camera on the stage axis.
      if (camera && (phaseRef.current !== 'idle' || isRollingRef.current || spin != null)) {
        camera.position.y = 0
      }
      if (camera && !reduced && !lockMotion) {
        camera.position.z = lerp(camera.position.z, clampHeroCameraDistance(cameraDistanceRef.current), 0.12)
      }

      if (lockMotion) {
        if (targetRotationRef.current) {
          const { x, y, z } = targetRotationRef.current;
          currentMesh.rotation.set(x, y, z);
          targetRotationRef.current = null;
        }
        currentMesh.position.set(
          restPositionRef.current.x, restPositionRef.current.y, restPositionRef.current.z,
        )
        setPhase('settled')
        isStable = true;
      } else if (phaseRef.current === 'spin' && landingRef.current) {
        const landing = landingRef.current
        const target = getSettledFaceRotation(landing.face, sides, numberNormalsRef.current, faceFramesRef.current)
        if (reduced) {
          // Reduced motion snaps to the exact commanded face without a decorative spin.
          currentMesh.rotation.set(target.x, target.y, target.z)
          currentMesh.position.set(landing.home.x, landing.home.y, landing.home.z)
          settledTokenRef.current = landing.token
          landingRef.current = null
          tumbleRef.current = null
          setSettledFace(landing.face)
          setSettledIdentity(landing.identity)
          setPhase('settled')
          const onSettle = onSettledRef.current
          if (onSettle) settleCallback = () => onSettle(landing.token, landing.face)
          isStable = true
        } else {
          if (landing.plan == null || landing.startedAt == null) {
            const tumble = tumbleRef.current
            let start: Quaternion
            let initialVelocity: RotationVector
            let initialAcceleration: RotationVector = { x: 0, y: 0, z: 0 }
            let spatialStart: RotationVector = { x: 0, y: 0, z: 0 }
            let spatialVelocity: RotationVector
            let spatialHome: RotationVector
            let spatialBounds: ThrowSpatialBounds
            // The launch clock starts with the throw, not with the response.
            let launchStartedAt = timestamp
            if (tumble) {
              spatialHome = tumble.home
              spatialBounds = tumble.bounds
              if (tumble.startedAt == null) {
                // The response arrived before the first tumble frame: continue
                // from the exact current pose and launch velocity.
                start = tumble.base
                initialVelocity = tumble.initialVelocity
                spatialVelocity = getThrowTumbleSpatialVelocity(
                  0, sides, tumble.launch, tumble.bounds,
                )
              } else {
                launchStartedAt = tumble.startedAt
                const throwElapsed = Math.max(0, timestamp - tumble.startedAt)
                start = getThrowTumbleQuaternion(
                  throwElapsed, sides, tumble.base, tumble.launch, tumble.initialVelocity,
                )
                initialVelocity = getThrowTumbleAngularVelocity(
                  throwElapsed, sides, tumble.base, tumble.launch, tumble.initialVelocity,
                )
                initialAcceleration = getThrowTumbleAngularAcceleration(
                  throwElapsed, sides, tumble.base, tumble.launch, tumble.initialVelocity,
                )
                spatialStart = getThrowTumbleSpatialPosition(
                  throwElapsed, sides, tumble.launch, tumble.bounds,
                )
                spatialVelocity = getThrowTumbleSpatialVelocity(
                  throwElapsed, sides, tumble.launch, tumble.bounds,
                )
              }
              tumbleRef.current = null
            } else {
              spatialHome = restPositionOf(currentMesh)
              spatialBounds = landing.bounds ?? boundsFor(currentMesh)
              spatialVelocity = getThrowTumbleSpatialVelocity(
                0, sides, launchRef.current, spatialBounds,
              )
              start = quaternionFromEuler({
                x: currentMesh.rotation.x,
                y: currentMesh.rotation.y,
                z: currentMesh.rotation.z,
              })
              initialVelocity = getThrowInitialVelocity(sides, launchRef.current)
            }
            const remaining = launchStartedAt + SPIN_DURATION_MS - timestamp
            const duration = resolveThrowLandingDuration(
              remaining,
              start,
              target,
              initialVelocity,
              sides,
              launchRef.current,
              initialAcceleration,
            )
            landing.plan = createThrowLanding(
              start,
              target,
              initialVelocity,
              duration,
              sides,
              launchRef.current,
              initialAcceleration,
            )
            landing.home = spatialHome
            landing.bounds = spatialBounds
            landing.spatialPlan = createThrowSpatialLanding(
              spatialStart,
              spatialVelocity,
              duration,
              sides,
              launchRef.current,
              spatialBounds,
            )
            if (camera) {
              fitThrowContactFloor(landing.spatialPlan, landing.plan, currentMesh.geometry, camera.position.z, spatialHome)
            }
            landing.startedAt = timestamp
          }
          const elapsed = Math.max(0, timestamp - landing.startedAt)
          const progress = Math.min(1, elapsed / landing.plan.duration)
          if (progress >= 1) {
            currentMesh.rotation.set(target.x, target.y, target.z)
            currentMesh.position.set(landing.home.x, landing.home.y, landing.home.z)
            settledTokenRef.current = landing.token
            landingRef.current = null
            tumbleRef.current = null
            setSettledFace(landing.face)
            setSettledIdentity(landing.identity)
            setPhase('settled')
            const onSettle = onSettledRef.current
            if (onSettle) settleCallback = () => onSettle(landing.token, landing.face)
            isStable = true
          } else {
            const sampled = sampleThrowLandingQuaternion(landing.plan, impactAngularTime(elapsed, landing.plan.duration))
            const pose = unwrapEulerNear(
              eulerFromQuaternion(sampled),
              { x: currentMesh.rotation.x, y: currentMesh.rotation.y, z: currentMesh.rotation.z },
            )
            currentMesh.rotation.set(pose.x, pose.y, pose.z)
            if (landing.spatialPlan) {
              const sampledOffset = sampleThrowSpatialLanding(landing.spatialPlan, elapsed)
              const offset = camera
                ? keepThrowPoseInStage(sampledOffset, currentMesh.geometry, sampled, camera.position.z, landing.home)
                : sampledOffset
              currentMesh.position.set(
                landing.home.x + offset.x,
                landing.home.y + offset.y,
                landing.home.z + offset.z,
              )
              if (contactShadow && camera && progress > 0.12 && progress < 0.9) {
                const at = landing.plan.duration * THROW_CONTACT_PROGRESS
                const poseAtContact = sampleThrowLandingQuaternion(landing.plan, impactAngularTime(at, landing.plan.duration))
                const offsetAtContact = sampleThrowSpatialLanding(landing.spatialPlan, at)
                renderThrowContactShadow(contactShadow, currentMesh.geometry, camera, viewportSizeRef.current,
                  landing.home, offsetAtContact, poseAtContact, progress)
              }
            }
          }
        }
      } else if (phaseRef.current === 'settled') {
        // The winning face stays presented; no winner keeps spinning (#6046).
        isStable = true;
      } else if (isRollingRef.current) {
        // The seeded throw starts immediately on activation and continues while
        // the authoritative face is in flight. No fixed Euler increments or
        // restart at response: the landing below starts from this exact pose
        // and angular velocity (#7234).
        if (!tumbleRef.current) {
          tumbleRef.current = beginTumble(currentMesh)
        }
        const tumble = tumbleRef.current
        if (tumble.startedAt == null) tumble.startedAt = timestamp - FRAME_FALLBACK_MS
        const throwElapsed = Math.max(0, timestamp - tumble.startedAt)
        // A late face or reduced motion shows a calm pending die, never an
        // endless tumble that reads like a result. Write it only on transition (#7413).
        const pending = reduced || isPendingAfterBudget(throwElapsed)
        if (pending && containerRef.current?.getAttribute('data-motion') !== 'pending') setPhase('pending')
        if (reduced) {
          currentMesh.position.set(tumble.home.x, tumble.home.y, tumble.home.z)
        } else {
          const sampled = getThrowTumbleQuaternion(
            throwElapsed, sides, tumble.base, tumble.launch, tumble.initialVelocity,
          )
          const pose = unwrapEulerNear(
            eulerFromQuaternion(sampled),
            { x: currentMesh.rotation.x, y: currentMesh.rotation.y, z: currentMesh.rotation.z },
          )
          currentMesh.rotation.set(pose.x, pose.y, pose.z)
          const spatial = getThrowTumbleSpatialPosition(
            throwElapsed, sides, tumble.launch, tumble.bounds,
          )
          currentMesh.position.set(
            tumble.home.x + spatial.x,
            tumble.home.y + spatial.y,
            tumble.home.z + spatial.z,
          )
        }
      } else if (targetRotationRef.current && !hiddenRef.current) {
        // The phase attribute must tell the truth while the die eases toward
        // its commanded face: consumers (diagnostics, tests, the idle wait)
        // read data-motion to know the die is at rest, and a stale 'idle'
        // during easing let a throw start from an arbitrary mid-ease pose.
        // The value effect can set phaseRef directly, so compare the rendered
        // attribute and write it only on transition (no per-frame churn).
        if (containerRef.current?.getAttribute('data-motion') !== 'target') setPhase('target')
        const { x, y, z } = targetRotationRef.current;
        // Reduced motion reaches the commanded face in the same frame: the
        // easing below is decorative and a reader who asked for less motion
        // should not watch the die travel there frame by frame (#6046).
        if (reduced) currentMesh.rotation.set(x, y, z);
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
        currentMesh.position.set(
          restPositionRef.current.x, restPositionRef.current.y, restPositionRef.current.z,
        )
        isStable = true;
      } else {
        setPhase('idle')
        // Continuous seeded rotation from the presented pose: no dwell, no upright
        // targets, no fixed repeating tour. Every occupied face is exposed over
        // time and the d2 flips continuously (#7233).
        const { x, y, z } = currentMesh.rotation
        const motion = idleMotionRef.current ?? (idleMotionRef.current = { base: { x, y, z }, elapsed: 0, seed: idleSeedRef.current })
        const hover = advanceIdleHover(idleHoverRef.current, idlePointer?.current ?? null, frameElapsedMs)
        motion.elapsed += frameElapsedMs * hover.speed
        const raw = getIdleRotation(motion.elapsed, sides, motion.base, motion.seed)
        const pose = unwrapEulerNear({ x: raw.x + hover.tiltX, y: raw.y + hover.tiltY, z: raw.z }, { x, y, z })
        currentMesh.rotation.set(pose.x, pose.y, pose.z)
        if (camera) frameIdleInStage(currentMesh, camera, viewportSizeRef.current)
      }
      if (phaseRef.current !== 'idle') { idleMotionRef.current = null }

      if (onPreviewFaceRef.current && !isRollingRef.current && phaseRef.current !== 'spin') {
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
      containerRef.current?.setAttribute(
        'data-die-position',
        `${currentMesh.position.x.toFixed(4)},${currentMesh.position.y.toFixed(4)},${currentMesh.position.z.toFixed(4)}`,
      )

      if (rendererRef.current && sceneRef.current && cameraRef.current) {
        rendererRef.current.render(sceneRef.current, cameraRef.current);
        // Winner-only art stays hidden while the die tumbles or spins to its winner.
        artLayerRef.current?.setHidden(
          phaseRef.current === 'tumble' || phaseRef.current === 'pending' || phaseRef.current === 'spin',
        );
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

      // Hand off only after the final rendered pose and art are on screen.
      if (settleCallback) settleCallback()
      animationFrameId = requestAnimationFrame(animate);
    };

    animate();

    return () => {
      if (animationFrameId !== null) {
        cancelAnimationFrame(animationFrameId);
      }
      document.removeEventListener('visibilitychange', handleVisibility)
      if (contactShadowEl) contactShadowEl.hidden = true
      if (rendererRef.current?.domElement) {
        rendererRef.current.domElement.style.transform = 'translate(-50%, -50%)';
      }
    };
    // A new spin token or motion preference restarts the loop with fresh clocks.
  }, [freeze, lockMotion, isRolling, sides, spin, spinToken, launch, reducedMotion, idlePaused, idlePointer])

  // A legitimate atlas rebuild creates a fresh, unrotated mesh, so the winning
  // orientation is reapplied when the face-art content signature changes. An
  // active authoritative spin owns the target until it has settled.
  useEffect(() => {
    artLayerRef.current?.setWinningFace(sides === 2 ? (value === 2 ? 2 : 1) : value)
    if (!isRolling && meshRef.current && phaseRef.current !== 'spin') {
      if (spin != null && settledTokenRef.current === spin.token && value === spin.face) return
      // Keep d2 strictly binary and settle on an upright face after a flip.
      const nextRotation = getSettledFaceRotation(value, sides, numberNormalsRef.current, faceFramesRef.current)
      if (lockMotion) {
        meshRef.current.rotation.set(nextRotation.x, nextRotation.y, nextRotation.z)
        targetRotationRef.current = null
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
    if (spin != null) return
    if (settledTokenRef.current == null && phaseRef.current !== 'settled') return
    settledTokenRef.current = null
    landingRef.current = null
    tumbleRef.current = null
    targetRotationRef.current = null
    if (meshRef.current) {
      meshRef.current.position.set(
        restPositionRef.current.x, restPositionRef.current.y, restPositionRef.current.z,
      )
    }
    setSettledFace(null)
    setSettledIdentity(null)
    phaseRef.current = 'idle'
    containerRef.current?.setAttribute('data-motion', 'idle')
  }, [spin, spinToken])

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
      <div
        ref={contactShadowRef}
        data-die-contact-shadow
        aria-hidden="true"
        hidden
        style={{
          position: 'absolute', left: '50%', top: '50%', height: '13px',
          background: 'radial-gradient(ellipse, rgb(0 0 0 / 92%) 0%, rgb(0 0 0 / 55%) 36%, transparent 72%)',
        }}
      />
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
