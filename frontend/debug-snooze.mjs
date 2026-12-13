import { chromium, request } from '@playwright/test'

const BASE = 'http://127.0.0.1:8002'
const username = `dbg${Date.now()}`
const password = 'Debug-Passw0rd!'

const api = await request.newContext({ baseURL: BASE })
const reg = await api.post('/api/v2/auth/register', {
  data: { username, email: `${username}@example.test`, password },
})
console.log('register', reg.status())
const login = await api.post('/api/v2/auth/login', { data: { username, password } })
const { access_token } = await login.json()
const headers = { Authorization: `Bearer ${access_token}` }
const csrfRes = await api.get('/api/v2/auth/csrf', { headers })
const { csrf_token } = await csrfRes.json()
const authHeaders = { ...headers, 'X-CSRF-Token': csrf_token, 'Content-Type': 'application/json' }

const t1 = await (await api.post('/api/v2/threads', { headers: authHeaders, data: { title: 'Debug Alpha', issues_remaining: 3, total_issues: 3 } })).json()
const t2 = await (await api.post('/api/v2/threads', { headers: authHeaders, data: { title: 'Debug Beta', issues_remaining: 3, total_issues: 3 } })).json()
console.log('threads', t1.id, t2.id)

const me = await (await api.get('/api/v2/auth/me', { headers })).json()
console.log('me id', me.id ?? me.user_id ?? me)

const browser = await chromium.launch()
const context = await browser.newContext({ baseURL: BASE })
await context.addInitScript((token) => {
  window.localStorage.setItem('auth_token', token)
}, access_token)
const page = await context.newPage()
page.on('console', (msg) => { if (msg.type() === 'error') console.log('console.error:', msg.text().slice(0, 200)) })

await page.goto('/', { waitUntil: 'domcontentloaded' })
await page.waitForTimeout(6000)
console.log('url after goto:', page.url())
console.log('html head:', (await page.content()).slice(0, 2000))
const bodyText = await page.locator('body').innerText().catch(() => '(none)')
console.log('body text:', bodyText.slice(0, 500))
process.exit(0)
await page.locator('#main-die-3d').click()
await page.locator('#rating-input').waitFor({ state: 'visible', timeout: 20000 })

const dump1 = await page.evaluate(() => ({ ...window.localStorage }))
console.log('localStorage after roll:', JSON.stringify(dump1, null, 2))

const dieState = await (await api.get('/api/v2/roll/die-state', { headers })).json()
console.log('die-state last_roll thread_id:', dieState?.last_roll?.thread_id)

await page.goto('/queue', { waitUntil: 'domcontentloaded' })
await page.locator('[data-testid="queue-thread-item"]').first().waitFor({ state: 'visible', timeout: 30000 })
await page.waitForTimeout(2000)
const dump2 = await page.evaluate(() => ({ ...window.localStorage }))
console.log('localStorage after reload:', JSON.stringify(dump2, null, 2))

// find the two rows and their snooze buttons
const rows = page.locator('[data-testid="queue-thread-item"]')
const count = await rows.count()
for (let i = 0; i < count; i++) {
  const row = rows.nth(i)
  const text = (await row.innerText()).split('\n')[0]
  console.log('row', i, JSON.stringify(text))
}

// open menu on the rolled row and inspect the snooze item
const rolledName = dieState?.last_roll?.thread_id === t1.id ? 'Debug Alpha' : 'Debug Beta'
const target = rows.filter({ hasText: rolledName }).first()
await target.locator('button[aria-label="Series actions"]').click()
const menu = page.getByRole('menu')
await menu.waitFor({ state: 'visible', timeout: 5000 })
const snooze = menu.getByRole('menuitem', { name: 'Snooze' })
console.log('snooze disabled?', await snooze.isDisabled(), 'title:', await snooze.getAttribute('title'))
await browser.close()
process.exit(0)
