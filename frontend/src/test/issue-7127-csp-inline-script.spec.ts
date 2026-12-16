/**
 * Issue #7127: keep the normal ComicPile browser console free of
 * application-generated CSP violations without weakening the deployed
 * `script-src 'self'` protection.
 *
 * Owner report (Firefox, deployed root): an inline script was blocked under
 * `script-src 'self'` with suggested hash
 * `sha256-SbZRXRcWSnGcWOEJkOHnm2bWrnvPoP+uehEq1TjAnig=` (script-src-elem).
 *
 * Static investigation of this build (source, built route HTML, and the
 * deployed production HTML) found no application-owned executable inline
 * script: every route HTML loads only same-origin external scripts
 * (`/appearance-boot.js` and the Vite module bundle), and the single inline
 * `<script>` payload is the `application/ld+json` structured-data block,
 * which is a data block, not an executable script, and is exempt from
 * script-src. Its SHA-256 does not match the reported hash, and neither do
 * the runtime JSON-LD payloads inserted by `structuredData.ts` (landing
 * graph or breadcrumb list) or the raw bytes of the external
 * `appearance-boot.js` (CSP hashes cover inline payloads, not `src`
 * scripts). No executable inline payload in the application matches the
 * reported hash, so there is no app-owned source to remove or move and no
 * CSP weakening is warranted.
 *
 * This spec guards that conclusion in the Chromium lane with the production
 * CSP header (`vercel.json`): root reload, authenticated Roll, and a
 * representative route navigation must produce no attributable
 * blocked-inline-script violation, while a deliberately inserted
 * unauthorized inline script must still be blocked. Theme pre-paint and
 * SEO/JSON-LD behavior must be preserved. The shared `page` fixture fails
 * on unexpected console errors, and this spec additionally captures
 * `securitypolicyviolation` events directly.
 *
 * Inventory IDs: REG-008
 */

import { expect, test, type Page } from './fixtures'
import { gotoRollPage } from './helpers'

const PRODUCTION_CSP =
  "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; img-src 'self' data: blob: https:; font-src 'self' https://fonts.gstatic.com; connect-src 'self' https://fonts.googleapis.com; frame-ancestors 'none'; form-action 'self'; base-uri 'self'; frame-src 'none';"

interface CspViolationRecord {
  blockedURI: string
  effectiveDirective: string
  violatedDirective: string
  disposition: string
  sourceFile: string
  lineNumber: number
  columnNumber: number
}

async function installProductionCsp(page: Page): Promise<void> {
  await page.route('**/*', async (route) => {
    const request = route.request()
    if (request.resourceType() !== 'document') {
      await route.continue()
      return
    }
    const response = await route.fetch()
    const headers = { ...response.headers(), 'content-security-policy': PRODUCTION_CSP }
    await route.fulfill({ response, headers })
  })
}

async function recordCspViolations(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const bag = (window as unknown as { __cspViolations?: unknown[] }).__cspViolations ?? []
    ;(window as unknown as { __cspViolations?: unknown[] }).__cspViolations = bag
    document.addEventListener('securitypolicyviolation', (event) => {
      bag.push({
        blockedURI: event.blockedURI,
        effectiveDirective: event.effectiveDirective,
        violatedDirective: event.violatedDirective,
        disposition: event.disposition,
        sourceFile: event.sourceFile,
        lineNumber: event.lineNumber,
        columnNumber: event.columnNumber,
      })
    })
  })
}

async function readCspViolations(page: Page): Promise<CspViolationRecord[]> {
  return page.evaluate(
    () =>
      ((window as unknown as { __cspViolations?: CspViolationRecord[] }).__cspViolations ?? []),
  )
}

function isBlockedInlineScript(record: CspViolationRecord): boolean {
  return (
    record.effectiveDirective.startsWith('script-src') &&
    record.blockedURI === 'inline'
  )
}

test.describe('Issue #7127: CSP inline-script guard', () => {
  test('root reload, authenticated Roll, and route navigation emit no blocked inline script', async ({
    page,
    authenticatedPage,
  }) => {
    await installProductionCsp(page)
    await recordCspViolations(page)

    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('#root')).toBeVisible()
    await page.reload({ waitUntil: 'domcontentloaded' })
    await expect(page.locator('#root')).toBeVisible()

    const rootViolations = (await readCspViolations(page)).filter(isBlockedInlineScript)
    expect(rootViolations).toEqual([])

    // Authenticated Roll with the production CSP applied on its own page.
    await installProductionCsp(authenticatedPage)
    await recordCspViolations(authenticatedPage)
    await authenticatedPage.goto('/', { waitUntil: 'domcontentloaded' })
    await gotoRollPage(authenticatedPage)
    await authenticatedPage.goto('/glossary', { waitUntil: 'domcontentloaded' })
    await expect(
      authenticatedPage.getByRole('heading', { name: /glossary/i }).first(),
    ).toBeVisible()

    const authenticatedViolations = (await readCspViolations(authenticatedPage)).filter(
      isBlockedInlineScript,
    )
    expect(authenticatedViolations).toEqual([])

    // Legitimate theme pre-paint and SEO behavior survived the CSP.
    await expect(page.locator('html')).toHaveAttribute('data-appearance-mode', /.+/)
    const structuredData = page.locator('script#comic-pile-structured-data[type="application/ld+json"]')
    await expect(structuredData).toHaveCount(1)
    expect((await structuredData.textContent()) ?? '').toContain('ComicPile')
  })

  test('a deliberately unauthorized inline script is still blocked by script-src self', async ({
    page,
    allowExpectedBrowserFailures,
  }) => {
    // The blocked probe is this test's own intent, not application noise.
    // The shared browser-health check would otherwise fail on the expected
    // CSP console error; the violation assertion below is the real guard.
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: 'Content Security Policy',
    })
    await installProductionCsp(page)
    await recordCspViolations(page)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('#root')).toBeVisible()

    await page.evaluate(() => {
      const probe = document.createElement('script')
      probe.id = 'csp-probe-7127'
      probe.textContent = 'window.__cspProbe7127 = true'
      document.head.appendChild(probe)
    })

    await expect
      .poll(async () => (await readCspViolations(page)).filter(isBlockedInlineScript).length)
      .toBeGreaterThan(0)
    const probeRan = await page.evaluate(
      () => (window as unknown as { __cspProbe7127?: boolean }).__cspProbe7127 ?? false,
    )
    expect(probeRan).toBe(false)
  })
})
