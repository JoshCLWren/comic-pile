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
 * scripts). Exact SHA-256 (base64) comparisons from this investigation:
 * reported `SbZRXRcWSnGcWOEJkOHnm2bWrnvPoP+uehEq1TjAnig=`; built/deployed
 * index JSON-LD block textContent (including the source block's leading
 * newline/indent and trailing newline/indent)
 * `kHeTLRMuPArwBxSZnoTF3jxg3egwg0ecBWXBdLchEK8=`; runtime landing JSON-LD
 * at the default canonical origin `https://comic-pile.vercel.app`
 * (`JSON.stringify(buildLandingStructuredData('https://comic-pile.vercel.app'))`,
 * compact JSON, no trailing newline; re-derived from
 * `buildLandingStructuredData` at this head — the payload embeds the
 * siteUrl origin, so any other origin argument yields a different hash)
 * `ZnYO3cn62D1uSKD/jTY6TfM9ZAwjuE+WWqd6kthNtaE=`; external
 * `appearance-boot.js` raw bytes (not an inline candidate)
 * `j5TpXfegIyO5KJbpr+SzsfaYpd7Xp5CUVUr/xE/Mihg=`. No executable inline
 * payload in the application matches the reported hash, so there is no
 * app-owned source to remove or move and no CSP weakening is warranted.
 * Remaining uncertainty is Firefox-only (for example content injected by
 * the browsing environment itself); this spec makes no claim about it.
 *
 * This spec guards that conclusion in the Chromium lane with the production
 * CSP header (`vercel.json`): root reload, authenticated Roll, and a
 * representative route navigation must produce no attributable
 * blocked-inline-script violation, while a deliberately inserted
 * unauthorized inline script must still be blocked. Theme pre-paint must
 * be preserved; the JSON-LD data block is covered by the static hash
 * evidence above and the existing SEO specs. The shared `page` fixture fails
 * on unexpected console errors, and this spec additionally captures
 * `securitypolicyviolation` events directly.
 *
 * Inventory IDs: REG-008
 */

import type { Page, Route } from '@playwright/test'
import { expect, test } from './fixtures'
import { createThread, gotoRollPage, waitForRollPageReady } from './helpers'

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

declare global {
  interface Window {
    __cspViolations?: CspViolationRecord[]
    __cspProbe7127?: boolean
  }
}

async function installProductionCsp(page: Page): Promise<void> {
  await page.route('**/*', async (route: Route) => {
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
    const bag = window.__cspViolations ?? []
    window.__cspViolations = bag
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
  return page.evaluate(() => window.__cspViolations ?? [])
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
    // A real eligible thread makes Roll render the die surface; the empty
    // queue still renders Roll, so readiness alone proves the load happened.
    await installProductionCsp(authenticatedPage)
    await recordCspViolations(authenticatedPage)
    await authenticatedPage.goto('/', { waitUntil: 'domcontentloaded' })
    await createThread(authenticatedPage, {
      title: 'CSP Roll Thread',
      issues_remaining: 3,
      total_issues: 3,
    })
    await gotoRollPage(authenticatedPage)
    await waitForRollPageReady(authenticatedPage)
    await authenticatedPage.locator('#main-die-3d').click()
    await expect(
      authenticatedPage.getByTestId('comic-header-title'),
    ).toContainText('CSP Roll Thread', { timeout: 15000 })
    await authenticatedPage.getByRole('button', { name: 'Read it' }).click()
    await expect(authenticatedPage.locator('#rating-input')).toBeVisible({ timeout: 15000 })

    const rollViolations = (await readCspViolations(authenticatedPage)).filter(isBlockedInlineScript)
    expect(rollViolations).toEqual([])

    await authenticatedPage.goto('/glossary', { waitUntil: 'domcontentloaded' })
    await expect(
      authenticatedPage.getByRole('heading', { name: /glossary/i }).first(),
    ).toBeVisible()

    const authenticatedViolations = (await readCspViolations(authenticatedPage)).filter(
      isBlockedInlineScript,
    )
    expect(authenticatedViolations).toEqual([])

    // Legitimate theme pre-paint survived the CSP on the anonymous root.
    await expect(page.locator('html')).toHaveAttribute('data-appearance-mode', /.+/)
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
    const probeRan = await page.evaluate(() => window.__cspProbe7127 ?? false)
    expect(probeRan).toBe(false)
  })
})
