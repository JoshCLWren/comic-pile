import {
  getCoverImage,
  isCoverImageWarm,
  preloadCoverImage,
  rememberLoadedCoverImage,
} from '../utils/coverImageSource'

/**
 * Grace period before a pending hero cover gets a medium stand-in. A fast hero
 * paints alone and costs no extra request. A slow hero no longer leaves the
 * face and the Rate warm layer without art (STEER-33 on #7445, after #7087).
 */
export const HERO_STAND_IN_DELAY_MS = 400

export interface FaceCoverLoad {
  /** Resolves once the face first paints art, or once both sizes failed. */
  settled: Promise<void>
  /** Stop the grace timer and ignore every later image event. */
  dispose(): void
}

/**
 * Load one die face cover into its projected image.
 *
 * The hero loads once, through the shared cover cache. The Rate warm-cover
 * upgrade reads the same cached element and promise for that exact URL, so one
 * request serves the face, the stand-in switch and Rate (STEER-34 on #7445).
 *
 * Phases, recorded on `data-hero-state` for the Rate handoff:
 * - Awaiting the hero: the shared load runs and the image shows nothing yet.
 * - Hero still pending after the grace period: the image shows the medium size
 *   as a stand-in. The shared load keeps the hero request alive.
 * - Hero arrived: the image switches to the hero in place. The hero is then an
 *   available image, so the switch needs no new request.
 * - Hero failed: the image keeps or loads the medium fallback.
 * - Both sizes failed: `onFail` removes the face, and the numeral shows.
 */
export function loadFaceCover(
  image: HTMLImageElement,
  heroSrc: string,
  fallbackSrc: string | null,
  onFail: () => void,
): FaceCoverLoad {
  const fallback = fallbackSrc !== null && fallbackSrc !== heroSrc ? fallbackSrc : null
  let disposed = false
  let displayed: string | null = null
  let fallbackFailed = false
  let timer: ReturnType<typeof setTimeout> | undefined
  let resolveSettled!: () => void
  const settled = new Promise<void>((resolve) => { resolveSettled = resolve })

  const stopTimer = () => {
    if (timer !== undefined) clearTimeout(timer)
    timer = undefined
  }
  const show = (src: string) => {
    displayed = src
    image.src = src
  }
  const fail = () => {
    stopTimer()
    image.dataset.state = 'error'
    onFail()
    resolveSettled()
  }
  const heroFailed = () => {
    stopTimer()
    image.dataset.heroState = 'failed'
    if (fallback === null || fallbackFailed) {
      fail()
    } else if (displayed !== fallback) {
      show(fallback)
    }
  }

  image.dataset.state = 'loading'
  image.dataset.heroState = 'pending'
  image.addEventListener('load', () => {
    if (disposed) return
    image.dataset.state = 'loaded'
    // Record the exact loaded variant so the Rate handoff can reuse it.
    // A remount still follows the browser's normal HTTP cache behavior.
    const loadedSrc = image.currentSrc || displayed
    if (loadedSrc) rememberLoadedCoverImage(loadedSrc, image)
    if (displayed === heroSrc) {
      stopTimer()
      image.dataset.heroState = 'loaded'
    }
    resolveSettled()
  })
  image.addEventListener('error', () => {
    if (disposed) return
    if (displayed === heroSrc) {
      // A painted hero that later errors leaves no art to keep.
      if (image.dataset.heroState === 'loaded') fail()
      else heroFailed()
      return
    }
    fallbackFailed = true
    // A pending hero can still paint the face; only both failures remove it.
    if (image.dataset.heroState !== 'pending') fail()
  })

  // The winning face keeps its high priority on the one shared hero request.
  const hero = getCoverImage(heroSrc, image.fetchPriority === 'high' ? 'high' : undefined)
  if (hero === null || isCoverImageWarm(heroSrc)) {
    // No shared cache here, or the hero already has pixels: show it directly.
    show(heroSrc)
  } else {
    void preloadCoverImage(heroSrc).then(() => {
      if (disposed || image.dataset.heroState !== 'pending') return
      // A failed shared load leaves no intrinsic size on the cached element.
      if (hero.naturalWidth > 0) show(heroSrc)
      else heroFailed()
    })
    if (fallback !== null) {
      timer = setTimeout(() => {
        timer = undefined
        if (disposed || displayed !== null || image.dataset.heroState !== 'pending') return
        show(fallback)
      }, HERO_STAND_IN_DELAY_MS)
    }
  }

  return {
    settled,
    dispose() {
      disposed = true
      stopTimer()
    },
  }
}
