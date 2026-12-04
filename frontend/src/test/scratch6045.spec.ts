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

interface Sample {
  width: number
  height: number
  top: number
  bottom: number
  left: number
  right: number
  extentX: number
  extentY: number
  paintedRatio: number
}

async function readProjection(page: Page): Promise<Sample> {
  const canvas = page.locator('#main-die-3d canvas')
  const rect = await canvas.boundingBox()
  const pngBase64 = (await canvas.screenshot()).toString('base64')
  const bounds = await page.evaluate(async (base64) => {
    const image = new Image()
    image.src = `data:image/png;base64,${base64}`
    await image.decode()
    const surface = document.createElement('canvas')
    surface.width = image.naturalWidth
    surface.height = image.naturalHeight
    const context = surface.getContext('2d')
    if (!context) throw new Error('no 2d')
    context.drawImage(image, 0, 0)
    const data = context.getImageData(0, 0, surface.width, surface.height).data
    const backgroundMatch = /rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(getComputedStyle(document.body).backgroundColor)
    const background = backgroundMatch
      ? [Number(backgroundMatch[1]), Number(backgroundMatch[2]), Number(backgroundMatch[3])]
      : [20, 23, 29]
    const pixel = (x: number, y: number) => {
      const index = (y * surface.width + x) * 4
      return [data[index], data[index + 1], data[index + 2]]
    }
    const painted = (x: number, y: number) => pixel(x, y).some((c, i) => Math.abs(c - background[i]) > 24)
    let minX = surface.width
    let minY = surface.height
    let maxX = -1
    let maxY = -1
    let sampled = 0
    let paintedCount = 0
    for (let y = 0; y < surface.height; y += 2) {
      for (let x = 0; x < surface.width; x += 2) {
        sampled += 1
        if (painted(x, y)) {
          paintedCount += 1
          if (x < minX) minX = x
          if (x > maxX) maxX = x
          if (y < minY) minY = y
          if (y > maxY) maxY = y
        }
      }
    }
    return { minX, minY, maxX, maxY, width: surface.width, height: surface.height, paintedRatio: paintedCount / sampled }
  }, pngBase64)
  const sx = (rect?.width ?? bounds.width) / bounds.width
  const sy = (rect?.height ?? bounds.height) / bounds.height
  return {
    width: rect?.width ?? bounds.width,
    height: rect?.height ?? bounds.height,
    left: bounds.minX * sx,
    right: (bounds.maxX + 1) * sx,
    top: bounds.minY * sy,
    bottom: (bounds.maxY + 1) * sy,
    extentX: (bounds.maxX - bounds.minX + 1) / bounds.width,
    extentY: (bounds.maxY - bounds.minY + 1) / bounds.height,
    paintedRatio: bounds.paintedRatio,
  }
}

const viewports = [
  { name: 'desktop-1440x900', width: 1440, height: 900 },
  { name: 'desktop-1024x768', width: 1024, height: 768 },
  { name: 'tablet-768x1024', width: 768, height: 1024 },
  { name: 'iphone-430x932', width: 430, height: 932 },
  { name: 'pixel-393x852', width: 393, height: 852 },
  { name: 'mobile-390x844', width: 390, height: 844 },
  { name: 'iphone-se-375x667', width: 375, height: 667 },
  { name: 'narrow-320x568', width: 320, height: 568 },
]

test('scratch measure', async ({ page }) => {
  test.setTimeout(300000)
  for (const viewport of viewports) {
    for (const die of DICE) {
      const selectedDie = { value: 6 }
      await installFixtures(page, selectedDie)
      await page.setViewportSize({ width: viewport.width, height: viewport.height })
      await page.goto('/', { waitUntil: 'domcontentloaded' })
      await expect(page.getByTestId('roll-stage')).toBeVisible()
      await selectDie(page, die, selectedDie)
      await expect(page.locator('[data-testid="main-die-3d"] canvas').first()).toBeVisible()
      await page.waitForTimeout(400)
      const stage = await page.locator('[data-testid="roll-stage"]').boundingBox()
      const dieBox = await page.locator('[data-testid="main-die-3d"]').boundingBox()
      let minX = 1
      let minY = 1
      let maxX = 0
      let maxY = 0
      let painted = 0
      for (let frame = 0; frame < 12; frame += 1) {
        await page.waitForTimeout(120)
        const sample = await readProjection(page)
        minX = Math.min(minX, sample.extentX)
        minY = Math.min(minY, sample.extentY)
        maxX = Math.max(maxX, sample.extentX)
        maxY = Math.max(maxY, sample.extentY)
        painted = Math.max(painted, sample.paintedRatio)
        if (frame === 0) {
          console.log(`DETAIL ${viewport.name} d${die} canvas=${sample.width.toFixed(1)}x${sample.height.toFixed(1)} bounds=${sample.left.toFixed(1)},${sample.top.toFixed(1)}-${sample.right.toFixed(1)},${sample.bottom.toFixed(1)} painted=${sample.paintedRatio.toFixed(3)}`)
        }
      }
      const stageLimit = Math.min(stage?.width ?? 0, stage?.height ?? 0)
      const dieLimit = Math.min(dieBox?.width ?? 0, dieBox?.height ?? 0)
      console.log(`MEASURE ${viewport.name} d${die} stage=${stage?.width.toFixed(0)}x${stage?.height.toFixed(0)} die=${dieBox?.width.toFixed(0)}x${dieBox?.height.toFixed(0)} envX=${minX.toFixed(3)}-${maxX.toFixed(3)} envY=${minY.toFixed(3)}-${maxY.toFixed(3)} vsStage=${(maxY * (dieBox?.height ?? 0) / stageLimit).toFixed(3)} vsDie=${(maxY * (dieBox?.height ?? 0) / dieLimit).toFixed(3)} painted=${painted.toFixed(3)}`)
    }
  }
})
