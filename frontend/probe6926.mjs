import { chromium } from '../node_modules/.pnpm/playwright-core@1.66.0/node_modules/playwright-core/index.mjs'
import { createServer } from 'node:http'
import { readFile } from 'node:fs/promises'
import path from 'node:path'

const root = path.resolve('static/react')
const mime = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.svg': 'image/svg+xml', '.png': 'image/png', '.woff2': 'font/woff2', '.ico': 'image/x-icon' }
const server = createServer(async (req, res) => {
  try {
    const url = new URL(req.url, 'http://x')
    let file = path.join(root, url.pathname === '/' ? 'index.html' : url.pathname)
    // SPA fallback: extensionless paths serve index.html
    if (!path.extname(url.pathname)) file = path.join(root, 'index.html')
    const data = await readFile(file)
    res.writeHead(200, { 'content-type': mime[path.extname(file)] ?? 'application/octet-stream' })
    res.end(data)
  } catch { res.writeHead(404); res.end('nf') }
})
await new Promise((r) => server.listen(9000, r))

const LIST_ID = 9
const entries = Array.from({ length: 35 }, (_, i) => ({
  id: 9000 + i, position: i, issue_id: 40000 + i, thread_id: 500 + i,
  series_name: `Series ${String(i + 1).padStart(2, '0')}`, issue_number: '1',
  status: 'unread', is_checkpoint: false, gate: 'none', skipped: false,
}))
const list = { id: LIST_ID, user_id: 1, name: 'Viewport List', description: 'x', mode: 'loose', issue_count: entries.length, created_at: '2026-09-14T03:00:00Z', updated_at: '2026-09-14T03:00:00Z', entries }
const reader = { entries: entries.map((e) => ({ ...e, availability: 'available', explanation: null })) }
const summary = { id: list.id, name: list.name, description: list.description, mode: list.mode, issue_count: list.issue_count, updated_at: list.updated_at }

async function install(page) {
  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'mock-access-token')
    Object.assign(window, { __COMIC_PILE_ACCESS_TOKEN: 'mock-access-token' })
  })
  await page.route('**/api/**', async (route) => {
    const req = route.request(); const url = new URL(req.url())
    const key = `${req.method()} ${url.pathname}`
    const answers = new Map([
      ['GET /api/v2/auth/me', { id: 1, username: 'reader', email: 'r@e.test', is_admin: false }],
      ['GET /api/v2/auth/csrf', { csrf_token: 'mock-csrf' }],
      ['GET /api/v2/reading-lists', [summary]],
      [`GET /api/v2/reading-lists/${LIST_ID}`, list],
      [`GET /api/v2/reading-lists/${LIST_ID}/reader`, reader],
      ['POST /api/v2/issues/cards', { items: [] }],
      ['POST /api/v2/queue-exclusions/status:check', { excluded_thread_ids: [], active_thread_ids: [] }],
      ['GET /api/v2/releases/sources', [{ source_id: 7, list_id: LIST_ID, thread_id: 500, external_identity_id: 'cv-1', provider_volume_id: 'v1', provider_title: 'Followed Volume', provider_publisher: 'Pub', provider_start_year: 2020, provider_issue_count: 40, enabled: true, last_synced_at: null }]],
      ['GET /api/v2/releases/sources/candidates', { candidates: [{ thread_id: 501, thread_title: 'Series 02 thread', external_identity_id: 'cv-2', provider_volume_id: 'v2', provider_title: 'Candidate Volume', provider_publisher: 'Pub', provider_start_year: 2021, provider_issue_count: 12, enableable: true }] }],
    ])
    if (answers.has(key)) return route.fulfill({ json: answers.get(key) })
    if (url.pathname.endsWith('/replacement-snapshots/latest')) return route.fulfill({ status: 404, json: { detail: 'No reversible replacement' } })
    if (key.startsWith('GET /api/v2/reading-lists/') && url.pathname.includes('definitions') || url.pathname.includes('shared')) return route.fulfill({ json: { definitions: [], definition: null, decisions: [] } })
    return route.fulfill({ json: {} })
  })
}

const browser = await chromium.launch()
for (const width of [320, 390, 834, 1280]) {
  const page = await browser.newPage({ viewport: { width, height: 720 } })
  page.on('console', (m) => { if (m.type() === 'error') console.log(`[${width}] console.error:`, m.text().slice(0, 200)) })
  await install(page)
  await page.goto(`http://localhost:9000/reading-lists/${LIST_ID}`)
  await page.getByTestId('reading-list-save-bar').waitFor({ state: 'visible', timeout: 15000 }).catch(() => console.log(`[${width}] save bar never visible`))
  const report = await page.evaluate(() => {
    const rootEl = document.getElementById('root')
    if (rootEl) rootEl.scrollTop = rootEl.scrollHeight
    const bar = document.querySelector('[data-testid="reading-list-save-bar"]')
    const spacer = document.querySelector('[data-testid="reading-list-save-bar-spacer"]')
    const release = document.querySelector('section[aria-labelledby="release-subscriptions-heading"]')
    const main = document.querySelector('[data-app-shell-ready] > main')
    const rect = (el) => el ? (() => { const r = el.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), height: Math.round(r.height), left: Math.round(r.left), right: Math.round(r.right) } })() : null
    const mobileNav = document.querySelector('nav[aria-label="Mobile navigation"]')
    const desktopNav = document.querySelector('nav[aria-label="Desktop navigation"]')
    const followBtn = [...document.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Follow')
    const lastReleaseBtns = [...(release?.querySelectorAll('button') ?? [])]
    return {
      vh: window.innerHeight,
      bar: rect(bar),
      spacer: rect(spacer),
      releaseSection: rect(release),
      mainPadBottom: main ? getComputedStyle(main).paddingBottom : null,
      mobileNav: rect(mobileNav),
      desktopNav: rect(desktopNav),
      navCollapsed: desktopNav?.getAttribute('data-nav-collapsed'),
      lastReleaseButton: rect(lastReleaseBtns[lastReleaseBtns.length - 1]),
      followButton: rect(followBtn),
      rootScrollTop: rootEl?.scrollTop, rootScrollHeight: rootEl?.scrollHeight, rootClientHeight: rootEl?.clientHeight,
      documentScrollingElement: document.scrollingElement?.tagName,
      bodyOverflow: getComputedStyle(document.body).overflow,
      htmlOverflow: getComputedStyle(document.documentElement).overflow,
    }
  })
  console.log(`\n=== width ${width} ===`)
  console.log(JSON.stringify(report, null, 1))
  await page.close()
}
await browser.close()
server.close()
