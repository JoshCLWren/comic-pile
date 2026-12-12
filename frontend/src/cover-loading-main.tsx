/**
 * Test-only harness for issue #6720: mounts the real shared ImageWithLoading
 * component in a deterministic layout so Chromium can assert actual network
 * requests instead of only the `loading` attribute.
 *
 * The URL constants are mirrored by the owning Playwright spec; none of these
 * hosts is contacted for real because the spec intercepts every request.
 */
import { createRoot } from 'react-dom/client'
import ImageWithLoading from './components/ImageWithLoading'

const NEAR = 'https://covers.example.test/near.jpg'
const EAGER_FALLBACK = 'https://covers.example.test/eager-fallback.jpg'
const EAGER_240 = 'https://covers.example.test/eager-240.jpg'
const EAGER_720 = 'https://covers.example.test/eager-720.jpg'
const RESPONSIVE_FALLBACK = 'https://covers.example.test/responsive-fallback.jpg'
const RESPONSIVE_WEBP = 'https://covers.example.test/responsive-face.webp'
const FAR_ONE = 'https://covers.example.test/far-one.jpg'
const FAR_TWO = 'https://covers.example.test/far-two.jpg'

/** Far covers sit well outside Chromium's native lazy preload distance. */
const OFFSCREEN_SPACER_PX = 8000

function Cover({
  testId,
  src,
  srcSet,
  sizes,
  sources,
  loading = 'lazy',
}: {
  testId: string
  src: string
  srcSet?: string
  sizes?: string
  sources?: { srcSet: string; type: string }[]
  loading?: 'eager' | 'lazy'
}) {
  return (
    <div data-testid={testId} style={{ width: 120, height: 180 }}>
      <ImageWithLoading
        src={src}
        alt=""
        loading={loading}
        width={120}
        height={180}
        srcSet={srcSet}
        sizes={sizes}
        sources={sources}
        showSpinner={false}
      />
    </div>
  )
}

function CoverLoadingHarness() {
  return (
    <main>
      <Cover testId="cover-near" src={NEAR} />
      <Cover
        testId="cover-eager"
        src={EAGER_FALLBACK}
        srcSet={`${EAGER_240} 240w, ${EAGER_720} 720w`}
        sizes="120px"
        loading="eager"
      />
      <Cover
        testId="cover-responsive"
        src={RESPONSIVE_FALLBACK}
        sources={[{ srcSet: RESPONSIVE_WEBP, type: 'image/webp' }]}
      />
      <div aria-hidden="true" style={{ height: OFFSCREEN_SPACER_PX }} />
      <Cover testId="cover-far-one" src={FAR_ONE} />
      <Cover testId="cover-far-two" src={FAR_TWO} />
    </main>
  )
}

const rootElement = document.getElementById('root')

if (!rootElement) {
  throw new Error('Root element not found')
}

createRoot(rootElement).render(<CoverLoadingHarness />)
