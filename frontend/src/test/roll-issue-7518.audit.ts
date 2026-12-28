/**
 * #7518 browser audit: the shared CBL catalog reads go out without the session
 * header, so the edge CDN can store them, while reader reads keep it.
 *
 * The real app opens the CBL Sources page against a mocked API. Every request
 * is recorded with its Authorization header. The roll offer is held until the
 * test ends, so a slow roll never hides a catalog request. The hold is a gate,
 * not a timer (#7759).
 */
import type { Page, Request } from '@playwright/test'
import { expect, test } from './fixtures'

const LAYOUTS = [
  { name: 'phone', width: 390, height: 844 },
  { name: 'desktop', width: 1440, height: 900 },
] as const

const SOURCE_NAME = 'Audit Public Order 7518'
const PUBLIC_READ = /^\/api\/v2\/(?:cblSources(?:\/\d+)?|cblOccurrences)$/

const catalogPage = {
  scope: 'folder',
  folder: '',
  query: null,
  breadcrumbs: [{ name: 'All shared reading lists', path: '' }],
  folders: [],
  items: [{
    id: 7518,
    name: SOURCE_NAME,
    source_path: 'Audit/Audit Public Order 7518.cbl',
    source_repository: 'JoshCLWren/CBL-ReadingLists',
    content_hash: 'audit-hash',
    revision_sha: 'audit-sha',
    declared_issue_count: 3,
  }],
  page: 1,
  page_size: 50,
  total: 1,
  catalog_total: 1,
  total_pages: 1,
  has_next: false,
  has_previous: false,
  next_page_token: null,
  previous_page_token: null,
}

type SeenRequest = { path: string; authorized: boolean }

async function installMockApi(page: Page, seen: SeenRequest[], offerHeld: Promise<void>): Promise<void> {
  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'mock-access-token')
    Object.assign(window, { __COMIC_PILE_ACCESS_TOKEN: 'mock-access-token' })
  })
  await page.route('**/api/**', async (route) => {
    const request: Request = route.request()
    const path = new URL(request.url()).pathname
    const key = `${request.method()} ${path}`
    seen.push({ path, authorized: request.headers().authorization !== undefined })
    if (key === 'POST /api/v2/roll/offer') {
      await offerHeld
      await route.fulfill({ status: 500, json: { detail: 'not part of this audit' } })
      return
    }
    const answers = new Map<string, object>([
      ['GET /api/v2/auth/me', { id: 1, username: 'auditor', email: 'auditor@example.test', is_admin: false }],
      ['GET /api/v2/auth/csrf', { csrf_token: 'mock-csrf' }],
      ['GET /api/v2/cblSources', catalogPage],
      ['GET /api/v2/globalCblDefinitions', { definitions: [], next_page_token: null }],
    ])
    const answer = answers.get(key)
    await route.fulfill({ json: answer ?? {} })
  })
}

test.describe('#7518 shared catalog reads are public', () => {
  for (const layout of LAYOUTS) {
    test(`catalog reads carry no session header at ${layout.name} width`, async ({ page }) => {
      await page.setViewportSize({ width: layout.width, height: layout.height })
      const seen: SeenRequest[] = []
      let releaseOffer = () => {}
      const offerHeld = new Promise<void>((resolve) => { releaseOffer = resolve })
      await installMockApi(page, seen, offerHeld)
      try {

      await page.goto('/cbl-sources', { waitUntil: 'domcontentloaded' })
      await expect(page.getByRole('heading', { name: 'Shared Reading Lists', level: 1 })).toBeVisible()
      const row = page.getByText(SOURCE_NAME).first()
      await expect(row).toBeVisible()
      const box = await row.boundingBox()
      expect(box?.width ?? 0).toBeGreaterThan(0)
      expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(layout.width)

      const publicReads = seen.filter(({ path }) => PUBLIC_READ.test(path))
      expect(publicReads.length).toBeGreaterThan(0)
      expect(publicReads.filter(({ authorized }) => authorized)).toEqual([])
      // The reader's own reads still carry the session header.
      expect(seen.some(({ path, authorized }) => !PUBLIC_READ.test(path) && authorized)).toBe(true)
      } finally {
        releaseOffer()
      }
    })
  }
})
