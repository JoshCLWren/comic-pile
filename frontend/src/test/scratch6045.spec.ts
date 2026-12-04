import { expect, type Page, test } from '@playwright/test'

const DICE = [2, 4, 6, 8, 10, 12, 20] as const

const thread = (id: number) => ({
  id,
  title: `Stage Comic ${id}`,
  issues_remaining: 2,
  queue_position: id,
  issue_id: id * 10,
  issue_number: '1',
  next_issue_id: id * 10,
  next_issue_number: '1',
  total_issues: 2,
  reading_progress: null,
  tags: [],
  route_labels: [],
  overflow_routes_count: 0,
})

async function installFixtures(page: Page, selectedDie: { value: number }) {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
  await page.context().route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const path = url.pathname
    if (path.endsWith('/v2/auth/me')) {
      return route.fulfill({ json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: {} } })
    }
    if (path.endsWith('/v2/auth/refresh')) return route.fulfill({ json: { access_token: 'test-access-token' } })
    if (path.endsWith('/v2/auth/csrf')) return route.fulfill({ json: { csrf_token: 'test-csrf' } })
    if (path.endsWith('/roll/die-state')) {
      return route.fulfill({ json: { die: selectedDie.value, default_die: 6, ladder: [...DICE], last_roll: null } })
    }
    if (path.endsWith('/roll/eligible-issue-ids')) {
      return route.fulfill({ json: {
        die: selectedDie.value,
        thread_ids: Array.from({ length: selectedDie.value }, (_, index) => index + 1),
        issue_ids: Array.from({ length: selectedDie.value }, (_, index) => (index + 1) * 10),
        pool_reason: 'ready',
      } })
    }
    if (path.endsWith('/issues/cards')) {
      const body = route.request().postDataJSON() as { issue_ids: number[] }
      return route.fulfill({ json: { items: (body.issue_ids ?? []).map((issueId) => ({
        issue_id: issueId,
        thread_id: issueId / 10,
        thread_title: `Stage Comic ${issueId / 10}`,
        issue_number: '1',
        status: 'unread',
        mapping_state: 'unmapped',
        has_confirmed_identity: false,
        cover_image_url: null,
      })) } })
    }
    if (path.endsWith('/roll/bootstrap')) {
      return route.fulfill({ json: {
        session_id: 1,
        user_id: 1,
        current_die: selectedDie.value,
        manual_die: null,
        pending_thread_id: null,
        last_rolled_result: null,
        session_mode: {
          active_bandwidth: 'balanced',
          predicted_bandwidth: 'balanced',
          bandwidth_confidence: 0.6,
          bandwidth_source: 'default',
          bandwidth_version: null,
          active_intent: 'momentum',
          predicted_intent: 'momentum',
          intent_confidence: 0.6,
          intent_source: 'default',
          intent_version: null,
          session_mode_correction_guidance: null,
        },
        active_thread: null,
        bandwidth: null,
        pool_reason: 'ready',
        last_read: null,
        snoozed_threads: [],
        snoozed_count: 0,
        rollable: Array.from({ length: 20 }, (_, index) => ({
          thread: thread(index + 1),
          issue: { id: (index + 1) * 10, number: '1' },
          routes: [],
          overflow_routes_count: 0,
        })),
      } })
    }
    if (path.endsWith('/reading-graph')) {
      return route.fulfill({ json: {
        status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [],
        affected_lists: [], affected_threads: [], unresolved_reference_count: 0,
      } })
    }
    if (path.includes('/tags')) return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
    if (path.endsWith('/comicvine')) return route.fulfill({ json: null })
    if (path.endsWith('/reader-context')) return route.fulfill({ json: null })
    if (path.endsWith('/reading-orders')) return route.fulfill({ json: { reading_orders: [] } })
    if (path.includes('/connected')) return route.fulfill({ json: { connected_threads: [] } })
    return route.fulfill({ json: [] })
  })
}

async function selectDie(page: Page, die: number, selectedDie: { value: number }) {
  if ((await page.viewportSize()?.width ?? 0) >= 768) {
    await page.locator('#die-selector').getByRole('button', { name: `d${die}`, exact: true }).click()
  } else {
    await page.getByRole('button', { name: /^current die d\d+$/i }).click()
    await page.getByRole('dialog', { name: 'Select Die' }).getByRole('button', { name: `d${die}`, exact: true }).click()
  }
  selectedDie.value = die
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText(`Candidates (${die})`)
}

async function readExtent(page: Page): Promise<{ x: number; y: number; left: number; top: number; right: number; bottom: number; w: number; h: number }> {
  const canvas = page.locator('#main-die-3d canvas')
  const rect = await canvas.boundingBox()
  const pngBase64 = (await canvas.screenshot()).toString('base64')
  return page.evaluate(async ({ base64, w, h }) => {
    const image = new Image()
    image.src = `data:image/png;base64,${base64}`
    await image.decode()
    const surface = document.createElement('canvas')
    surface.width = image.naturalWidth
    surface.height = image.naturalHeight
    const context = surface.getContext('2d')!
    context.drawImage(image, 0, 0)
    const data = context.getImageData(0, 0, surface.width, surface.height).data
    const m = /rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(getComputedStyle(document.body).backgroundColor)
    const bg = m ? [Number(m[1]), Number(m[2]), Number(m[3])] : [20, 23, 29]
    const pix = (x: number, y: number) => {
      const i = (y * surface.width + x) * 4
      return [data[i], data[i + 1], data[i + 2]]
    }
    let minX = surface.width, minY = surface.height, maxX = -1, maxY = -1
    for (let y = 0; y < surface.height; y += 2) {
      for (let x = 0; x < surface.width; x += 2) {
        const p = pix(x, y)
        if (p.some((c, i) => Math.abs(c - bg[i]) > 24)) {
          if (x < minX) minX = x
          if (x > maxX) maxX = x
          if (y < minY) minY = y
          if (y > maxY) maxY = y
        }
      }
    }
    const sx = w / surface.width
    const sy = h / surface.height
    return {
      x: (maxX - minX + 1) / surface.width,
      y: (maxY - minY + 1) / surface.height,
      left: minX * sx,
      top: minY * sy,
      right: (maxX + 1) * sx,
      bottom: (maxY + 1) * sy,
      w,
      h,
    }
  }, { base64: pngBase64, w: rect?.width ?? 0, h: rect?.height ?? 0 })
}

test('scratch dense envelope', async ({ page }) => {
  test.setTimeout(600000)
  for (const viewport of [
    { name: 'desktop', width: 1440, height: 900 },
    { name: 'mobile', width: 390, height: 844 },
    { name: 'narrow', width: 320, height: 568 },
  ]) {
    for (const die of DICE) {
      const selectedDie = { value: 6 }
      await installFixtures(page, selectedDie)
      await page.setViewportSize({ width: viewport.width, height: viewport.height })
      await page.goto('/', { waitUntil: 'domcontentloaded' })
      await expect(page.getByTestId('roll-stage')).toBeVisible()
      await selectDie(page, die, selectedDie)
      await expect(page.locator('#main-die-3d canvas').first()).toBeVisible()
      await page.waitForTimeout(300)
      let maxX = 0, maxY = 0, minX = 1, minY = 1
      let minLeft = 1e9, maxRight = 0, minTop = 1e9, maxBottom = 0
      let canvasW = 0, canvasH = 0
      for (let frame = 0; frame < 36; frame += 1) {
        await page.waitForTimeout(35)
        const sample = await readExtent(page)
        canvasW = sample.w
        canvasH = sample.h
        maxX = Math.max(maxX, sample.x)
        maxY = Math.max(maxY, sample.y)
        minX = Math.min(minX, sample.x)
        minY = Math.min(minY, sample.y)
        minLeft = Math.min(minLeft, sample.left)
        maxRight = Math.max(maxRight, sample.right)
        minTop = Math.min(minTop, sample.top)
        maxBottom = Math.max(maxBottom, sample.bottom)
      }
      console.log(`DENSE ${viewport.name} d${die} canvas=${canvasW}x${canvasH} env=${maxX.toFixed(3)}x${maxY.toFixed(3)} faceMin=${minX.toFixed(3)}x${minY.toFixed(3)} touch=${minLeft.toFixed(1)},${minTop.toFixed(1)}-${maxRight.toFixed(1)},${maxBottom.toFixed(1)}`)
    }
  }
})
