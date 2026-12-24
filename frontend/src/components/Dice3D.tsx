import { crossfadeReducedFace } from './diceReducedFaceFade'
import './diceReducedFaceFade.css'
import { advanceIdleHover } from './diceIdleHover'
import { useRef, useEffect, useLayoutEffect, useState } from 'react'
import * as THREE from 'three'
import { HERO_CAMERA_DISTANCE } from './diceGeometryPrimitives'
import { getDiceRenderConfigForSides, NIGHT_SHIFT_DIE_COLOR } from './diceRenderConfig'
import { DiceFallbackSurface } from './DiceFallbackSurface'
import { getWinningDiceFaceArt, resolveDiceFaceArt } from './diceFaceArt'
import { applyDiceCanvasSize, resolveDiceCanvasSize } from './diceCanvasSizing'
import { isSameView, readDiceStage, type DiceStageView } from './diceStageView'
import { ComicWallView, createDiceTable, placeCamera, type DiceTable } from './diceTable'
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
import { getProjectedCenterOffsetPx, lerp, type FaceRotation, type ProjectedOffset } from './diceProjection'
import {
  getIdleRotation,
  hashIdleSeed,
  getSettledFaceRotation,
  prefersReducedMotionFallback,
  serializeDiceFaceArt,
  unwrapEulerNear,
  type ActiveSpin,
  type DiceMotionPhase,
} from './diceMotion'
import { eulerFromQuaternion, quaternionFromEuler, resolveThrowSeed, type RotationVector } from './diceThrowMotion'
import { ABOVE, DieThrow, ThrowPlans, PENDING_AFTER_MS, solidOfGeometry, TABLE_DEPTH, type DieFrame, type DieView } from './diceThrow'
import { browserDiceResources } from './diceSceneResources'
const FRAME_FALLBACK_MS = 16
const FLAT_FACE_MS = 1000

interface ThrowState {
  motion: DieThrow
  launch: DiceLaunchContext | null
  startedAt: number | null
}

interface LandingState {
  token: number
  face: number
  identity: ActiveSpin['identity']
  aimed: boolean
}

function restPositionOf(mesh: THREE.Mesh | null): RotationVector {
  if (!mesh) return { x: 0, y: 0, z: 0 }
  return { x: mesh.position.x, y: mesh.position.y, z: mesh.position.z }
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
  heroFov,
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
  const tableRef = useRef<DiceTable | null>(null)
  const wallRef = useRef(new ComicWallView())
  /** Where the throw has taken the camera; null when it is straight above. */
  const dieViewRef = useRef<DieView | null>(null)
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
  /** Canvas size, and where the die's own box sits in it. */
  const viewRef = useRef<DiceStageView>({ width: 200, height: 200, x: 0, y: 0, boxWidth: 200, boxHeight: 200 })
  const syncSizeRef = useRef<(() => void) | null>(null)
  const stageWideRef = useRef(false)
  const pixelRatioRef = useRef(1)
  const isRollingRef = useRef<boolean>(isRolling)
  const onRollCompleteRef = useRef<(() => void) | null>(onRollComplete)
  const onSettledRef = useRef<((token: number, face: number) => void) | null>(onSettled)
  const faceArtRef = useRef(faceArt)
  const valueRef = useRef(value)
  const fovRef = useRef(heroFov ?? 50)
  const hero = heroFov !== undefined
  const zRef = useRef(hero ? HERO_CAMERA_DISTANCE : 4)
  const phaseRef = useRef<DiceMotionPhase>('idle')
  const requestPaintRef = useRef<(() => void) | null>(null)
  const lastFrameAtRef = useRef<number | null>(null)
  const showcaseOrderRef = useRef<number[]>([])
  const previewFaceRef = useRef<number | null>(null)
  const onPreviewFaceRef = useRef(onPreviewFace)
  onPreviewFaceRef.current = onPreviewFace
  // Pose and clock of the current idle rotation; cleared whenever another phase moves the die (#7233).
  const idleMotionRef = useRef<{ base: FaceRotation; elapsed: number; seed: number } | null>(null)
  const idleSeedRef = useRef(0)
  const throwRef = useRef<ThrowState | null>(null)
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
  fovRef.current = heroFov ?? 50;
  zRef.current = heroFov === undefined ? 4 : HERO_CAMERA_DISTANCE;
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

    const scene = new THREE.Scene();
    sceneRef.current = scene;

    const camera = resources.camera(w / h, fovRef.current);
    camera.position.set(0, 0, zRef.current);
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

    // The die is framed by its own box but drawn on the whole stage, so a throw
    // has the stage to cross (#7522).
    const canvas = renderer.domElement;
    const applySize = () => {
      if (!container.clientWidth || !container.clientHeight) {
        // The stage left the screen with the die on it; the shell's wall did not (#8014).
        wallRef.current.reset();
        return;
      }
      const view = readDiceStage(container, throwRef.current !== null || dieViewRef.current !== null || stageWideRef.current);
      // Re-resolve the pixel ratio on resize (zoom / display moves change it
      // alongside the CSS size) so the buffer and viewport stay pinned together.
      const size = resolveDiceCanvasSize(view.width, view.height, window.devicePixelRatio);
      if (pixelRatioRef.current === size.pixelRatio && isSameView(viewRef.current, view)) return;
      viewRef.current = view;
      pixelRatioRef.current = size.pixelRatio;
      camera.aspect = view.boxWidth / view.boxHeight;
      camera.setViewOffset(view.boxWidth, view.boxHeight, view.x, view.y, view.width, view.height);
      applyDiceCanvasSize(renderer, size);
      canvas.style.left = `calc(50% + ${view.x + (view.width - view.boxWidth) / 2}px)`;
      canvas.style.top = `calc(50% + ${view.y + (view.height - view.boxHeight) / 2}px)`;
      artLayerRef.current?.syncBox(view.width, view.height, '');
      if (artLayerRef.current) Object.assign(artLayerRef.current.root.style, { left: canvas.style.left, top: canvas.style.top });
      if (dieViewRef.current) wallRef.current.show(container, camera, view, zRef.current);
      // A resized canvas is blank until it is drawn: do that before the next paint.
      const mesh = meshRef.current;
      if (mesh) {
        renderer.render(scene, camera);
        artLayerRef.current?.update(mesh, camera, view.width, view.height);
      }
      requestPaintRef.current?.()
    };
    syncSizeRef.current = applySize;

    let resizeObserver: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      resizeObserver = new ResizeObserver(() => applySize());
      resizeObserver.observe(container);
      const stage = container.closest('.roll-stage');
      if (stage) resizeObserver.observe(stage);
    }

    container.appendChild(renderer.domElement);

    // Center the canvas inside its position:relative container.
    canvas.style.position = 'absolute';
    canvas.style.top = '50%';
    canvas.style.left = '50%';
    canvas.style.transform = 'translate(-50%, -50%)';

    // Cover art lives in a DOM layer over the canvas (#6104): plain image
    // elements projected with CSS matrix3d, never WebGL textures.
    const artLayer = new DiceArtLayer(container);
    artLayer.syncBox(w, h, canvas.style.transform);
    artLayerRef.current = artLayer;
    viewRef.current = { width: w, height: h, x: 0, y: 0, boxWidth: w, boxHeight: h };
    applySize();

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
    const table = createDiceTable(scene, renderer);
    tableRef.current = table;

    const fillLight = new THREE.DirectionalLight(0xffffff, 0.3);
    fillLight.position.set(-3, -3, 3);
    scene.add(fillLight);

    return () => {
      if (resizeObserver) resizeObserver.disconnect();
      canvas.removeEventListener('webglcontextlost', handleContextLost);
      syncSizeRef.current = null;
      wallRef.current.reset();
      table.dispose();
      tableRef.current = null;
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
    if (camera && (reducedMotion || lockMotion)) {
      camera.fov = fovRef.current
      camera.updateProjectionMatrix()
    }
  }, [heroFov, lockMotion, reducedMotion])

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
    const comicAtlas = currentFaceArt === null ? null : createComicTextureAtlas(sides, resolvedConfig, currentFaceArt, hero);
    const atlasInfo = comicAtlas ?? createTextureAtlas(sides, resolvedConfig, hero);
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
        .setFaces(faceFramesRef.current, resolveDiceFaceArt(currentFaceArt, sides), sides, (face) => {
          if (artGenerationRef.current === artGeneration) comicAtlas?.coverFace(face)
        }, atlasInfo.mirrors)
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
    if (!throwRef.current && !landingRef.current) {
      restPositionRef.current = restPositionOf(mesh)
    }
    sceneRef.current.add(mesh);
    meshRef.current = mesh;

    previousSidesRef.current = sides;
  }, [resources, sides, color, renderConfig, faceArtSignature, hero]);

  useEffect(() => {
    if (!rendererRef.current) return;

    let animationFrameId: number | null = null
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

    const beginThrow = (meshInstance: THREE.Mesh): ThrowState => {
      stageWideRef.current = true
      syncSizeRef.current?.()
      stageWideRef.current = false
      const { x, y, width, height, boxWidth, boxHeight } = viewRef.current
      const reach = zRef.current + TABLE_DEPTH
      const pixel = (Math.tan((fovRef.current * Math.PI) / 360) / (boxHeight / 2)) * reach
      const faces = new Map(Array.from({ length: sides }, (_, index) => [index + 1, quaternionFromEuler(
        getSettledFaceRotation(index + 1, sides, numberNormalsRef.current, faceFramesRef.current),
      )]))
      return {
        launch: launchRef.current,
        startedAt: null,
        motion: new DieThrow({
          plans: new ThrowPlans(
            solidOfGeometry(meshInstance.geometry.getAttribute('position')), sides, resolveThrowSeed(launchRef.current),
          ),
          faces,
          table: {
            x: Math.min(boxWidth / 2 - x, x + width - boxWidth / 2) * pixel,
            y: Math.min(boxHeight / 2 - y, y + height - boxHeight / 2) * pixel,
          },
          seed: resolveThrowSeed(launchRef.current),
        }, {
          position: restPositionOf(meshInstance),
          rotation: quaternionFromEuler(meshInstance.rotation),
        }, dieViewRef.current ?? undefined),
      }
    }

    const showFrame = (meshInstance: THREE.Mesh, { position, rotation, view, thrown }: DieFrame) => {
      const { x, y, z } = meshInstance.rotation
      const pose = unwrapEulerNear(eulerFromQuaternion(rotation), { x, y, z })
      meshInstance.rotation.set(pose.x, pose.y, pose.z)
      meshInstance.position.set(position.x, position.y, position.z)
      tableRef.current?.shade(position.z, thrown)
      const camera = cameraRef.current
      if (!camera || !containerRef.current) return
      dieViewRef.current = view
      containerRef.current.setAttribute('data-die-view', `${view.tilt.toFixed(5)},${view.distance.toFixed(4)},${view.x.toFixed(4)},${view.y.toFixed(4)}`)
      placeCamera(camera, view, zRef.current)
      wallRef.current.show(containerRef.current, camera, viewRef.current, zRef.current)
    }

    /** Back to the camera straight above, when nothing is thrown. */
    const resetView = () => {
      if (dieViewRef.current === null) return
      dieViewRef.current = null
      containerRef.current?.removeAttribute('data-die-view')
      if (cameraRef.current) placeCamera(cameraRef.current, ABOVE, zRef.current)
      wallRef.current.reset()
      tableRef.current?.shade(0, 0)
      syncSizeRef.current?.()
    }

    const mesh = meshRef.current
    if (spin != null && settledTokenRef.current !== spin.token && mesh) {
      if (landingRef.current?.token !== spin.token) {
        landingRef.current = {
          token: spin.token,
          face: spin.face,
          aimed: false,
          identity: {
            issueId: spin.issueId,
            threadId: spin.threadId,
            identityLabel: spin.identityLabel,
          },
        }
        setSettledFace(null)
        setSettledIdentity(null)
      }
      setPhase('spin')
    } else if (spin == null && isRolling) {
      // A retry brings a new launch: throw the calm die again (#7522).
      if (mesh && !landingRef.current && throwRef.current?.launch !== launchRef.current) {
        throwRef.current = beginThrow(mesh)
      }
      // Reduced motion gets a still, clearly pending die instead of the tumble (#7413).
      setPhase(reducedMotionRef.current ? 'pending' : 'tumble')
    } else if (spin == null && settledTokenRef.current === null) {
      if (!isRolling) {
        throwRef.current = null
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
      animationFrameId = null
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
      let settleCallback: (() => void) | null = null

      // Ease the hero camera to a new denomination's framing; the initial
      // mount already set the exact distance, so this only affects switches (#6965).
      const camera = cameraRef.current
      // The idle framing offset is presentation-only; every other phase keeps
      // the camera on the stage axis.
      if (!throwRef.current && phaseRef.current !== 'settled' && phaseRef.current !== 'spin' && !isRollingRef.current) resetView()
      if (camera && dieViewRef.current === null && (phaseRef.current !== 'idle' || isRollingRef.current || spin != null)) {
        camera.position.y = 0
      }
      if (camera && !reduced && !lockMotion && Math.abs(camera.fov - fovRef.current) > 0.0001) {
        camera.fov = lerp(camera.fov, fovRef.current, 0.12)
        camera.updateProjectionMatrix()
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
          // The pending throw enlarged the canvas even without a camera view.
          throwRef.current = null
          resetView()
          syncSizeRef.current?.()
          // Capture the old pose in this frame: WebGL need not preserve its drawing buffer.
          const renderer = rendererRef.current
          if (renderer && sceneRef.current && camera) {
            renderer.render(sceneRef.current, camera)
            crossfadeReducedFace(renderer.domElement, artLayerRef.current?.root)
          }
          currentMesh.rotation.set(target.x, target.y, target.z)
          const home = restPositionRef.current
          currentMesh.position.set(home.x, home.y, home.z)
          settledTokenRef.current = landing.token
          landingRef.current = null
          setSettledFace(landing.face)
          setSettledIdentity(landing.identity)
          setPhase('settled')
          const onSettle = onSettledRef.current
          if (onSettle) settleCallback = () => onSettle(landing.token, landing.face)
          isStable = true
        } else {
          // The die is in the hand until now: throw it, and leave it where it stops.
          const roll = (throwRef.current ??= beginThrow(currentMesh))
          roll.startedAt ??= timestamp - FRAME_FALLBACK_MS
          const elapsed = Math.max(0, timestamp - roll.startedAt)
          if (!landing.aimed) {
            roll.motion.land(landing.face)
            landing.aimed = true
          }
          if (elapsed >= roll.motion.endsAt) {
            showFrame(currentMesh, roll.motion.sample(elapsed))
            settledTokenRef.current = landing.token
            landingRef.current = null
            throwRef.current = null
            setSettledFace(landing.face)
            setSettledIdentity(landing.identity)
            setPhase('settled')
            const onSettle = onSettledRef.current
            if (onSettle) settleCallback = () => onSettle(landing.token, landing.face)
            isStable = true
          } else {
            showFrame(currentMesh, roll.motion.sample(elapsed))
          }
        }
      } else if (phaseRef.current === 'settled') {
        // The winning face stays presented; no winner keeps spinning (#6046).
        isStable = true;
      } else if (isRollingRef.current) {
        // The tap picks the die up; it is shaken in the hand until its face is
        // known. A very late answer, or reduced motion, is shown as pending (#7522).
        const roll = (throwRef.current ??= beginThrow(currentMesh))
        roll.startedAt ??= timestamp - FRAME_FALLBACK_MS
        const elapsed = Math.max(0, timestamp - roll.startedAt)
        const pending = reduced || elapsed > PENDING_AFTER_MS
        if (pending && containerRef.current?.getAttribute('data-motion') !== 'pending') setPhase('pending')
        if (!reduced) showFrame(currentMesh, roll.motion.sample(elapsed))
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
        // Frame the physical pivot, not the rotating silhouette. A right-handed
        // perspective camera looking down -Z shares the pivot's world Y.
        if (camera) camera.position.y = restPositionRef.current.y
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
        const isIdleRotating = phaseRef.current === 'idle' && !isStable
        rendererRef.current.render(sceneRef.current, cameraRef.current);
        // Winner-only art stays hidden while the die tumbles or spins to its winner.
        artLayerRef.current?.setHidden(
          phaseRef.current === 'tumble' || phaseRef.current === 'pending' || phaseRef.current === 'spin',
        );
        if (rendererRef.current.domElement && meshRef.current && isStable && !isIdleRotating && dieViewRef.current === null) {
          const { width: w, height: h } = viewRef.current;
          const { x, y } = getProjectedCenterOffsetPx(meshRef.current, cameraRef.current, w, h);
          const easedX = lerp(opticalOffsetRef.current.x, x, 0.12);
          const easedY = lerp(opticalOffsetRef.current.y, y, 0.12);
          opticalOffsetRef.current = { x: easedX, y: easedY };
          rendererRef.current.domElement.style.transform =
            `translate(calc(-50% + ${easedX.toFixed(2)}px), calc(-50% + ${easedY.toFixed(2)}px))`;
        }
        // The art layer rides the same optical-centring transform as the canvas
        // and is re-projected from the freshly rendered mesh pose every frame.
        const { width: w, height: h } = viewRef.current;
        artLayerRef.current?.syncBox(w, h, rendererRef.current.domElement.style.transform);
        artLayerRef.current?.update(currentMesh, cameraRef.current, w, h);
      }

      // Hand off only after the final rendered pose and art are on screen.
      if (settleCallback) settleCallback()
      if (!reduced) animationFrameId = requestAnimationFrame(animate)
    };

    requestPaintRef.current = () => {
      if (animationFrameId === null) animationFrameId = requestAnimationFrame(animate)
    }
    requestPaintRef.current()

    return () => {
      requestPaintRef.current = null
      if (animationFrameId !== null) {
        cancelAnimationFrame(animationFrameId);
      }
      document.removeEventListener('visibilitychange', handleVisibility)
      if (rendererRef.current?.domElement) {
        rendererRef.current.domElement.style.transform = 'translate(-50%, -50%)';
      }
    };
    // A new spin token or motion preference restarts the loop with fresh clocks.
  }, [freeze, lockMotion, isRolling, sides, spin, spinToken, launch, reducedMotion, idlePaused, idlePointer])

  // A still canvas only needs another paint when its inputs actually change.
  useEffect(() => { requestPaintRef.current?.() }, [artReady, faceArtSignature, value, renderConfig])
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
    throwRef.current = null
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

  // Without 3D there is no landing to wait for: hand the result on after a
  // moment to see the flat face.
  useEffect(() => {
    if (!showArtFallback || spin == null || settledTokenRef.current === spin.token) return
    const timer = setTimeout(() => {
      settledTokenRef.current = spin.token
      onSettledRef.current?.(spin.token, spin.face)
    }, FLAT_FACE_MS)
    return () => clearTimeout(timer)
  }, [showArtFallback, spin])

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
