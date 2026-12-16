/**
 * Issue #7023 — IssueAffinityPanel end-to-end (#7062 UI slice).
 *
 * Real authenticated Chromium against the local Rust backend: a seeded
 * reader's rated history (thread-level manual creator credits plus ratings
 * written through the real issue PATCH) drives the exact-issue affinity
 * estimate shown on the Roll direct-read surface.
 * The over-bounds 422 case is the one exception to real-backend reads:
 * reaching the server's 100k-row bound is not a cheap fixture, so that
 * single response is fulfilled at the browser route (the rollout pattern
 * used for stubbed error states elsewhere in this suite).
 *
 * Inventory: ROLL-025
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import {
  authHeaders,
  dismissRollNudgeIfPresent,
  gotoRollPage,
  rollPoolThreadByTitle,
  startRequestLedger,
} from './helpers'
import { openRollCandidates } from './rollCandidates'

const WRITER_CREDIT = [{ name: 'Writer One', roles: ['writer'] }]

interface SeedThreadResult {
  threadId: number
  issueIds: number[]
}

interface AffinityBody {
  status: string
  estimate: number | null
  contributions: Array<{ display_label: string | null; contribution: number }>
}

/**
 * Create one owned thread (with thread-level manual creator credits —
 * pass `credits: []` for a bare thread), materialize its issues, and
 * rate the leading issues through the real v2 issue PATCH — the same
 * direct-rating write the UI commits.
 */
async function seedThread(
  page: Page,
  seed: {
    title: string
    issueCount: number
    credits: Array<{ name: string; roles: string[] }>
    ratings?: number[]
  },
): Promise<SeedThreadResult> {
  const headers = await authHeaders(page)
  const createResponse = await page.request.post('/api/v2/threads', {
    headers,
    data: {
      title: seed.title,
      issues_remaining: seed.issueCount,
      manual_creator_credits: seed.credits,
    },
  })
  expect(createResponse.ok(), await createResponse.text()).toBeTruthy()
  // SAFETY: the thread create contract returns the new thread id.
  const created = (await createResponse.json()) as { id: number }

  const rangeResponse = await page.request.post(`/api/v2/threads/${created.id}/issues`, {
    headers,
    data: { issue_range: `1-${seed.issueCount}` },
  })
  expect(rangeResponse.ok(), await rangeResponse.text()).toBeTruthy()

  const listResponse = await page.request.get(
    `/api/v2/threads/${created.id}/issues?page_size=100`,
    { headers },
  )
  expect(listResponse.ok(), await listResponse.text()).toBeTruthy()
  // SAFETY: the thread issues list contract returns ordered issue rows.
  const list = (await listResponse.json()) as {
    issues: Array<{ id: number; issue_number: string }>
  }
  const ordered = [...list.issues].sort(
    (a, b) => Number(a.issue_number) - Number(b.issue_number),
  )
  expect(ordered).toHaveLength(seed.issueCount)

  for (const [index, rating] of (seed.ratings ?? []).entries()) {
    const issueId = ordered[index].id
    const rated = await page.request.patch(`/api/v2/issues/${issueId}`, {
      headers,
      data: {
        status: 'read',
        rating,
        idempotency_key: `e2e-affinity-${issueId}-${Date.now()}-${index}`,
        source: 'direct',
      },
    })
    expect(rated.ok(), await rated.text()).toBeTruthy()
  }

  return { threadId: created.id, issueIds: ordered.map((issue) => issue.id) }
}

/** Read the affinity verdict straight from the API (not the browser ledger). */
async function fetchAffinity(page: Page, issueId: number): Promise<AffinityBody> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/issues/${issueId}/affinity`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the affinity response contract carries the typed status/estimate.
  return (await response.json()) as AffinityBody
}

/** Open the exact target issue on the real Roll direct-read surface. */
async function openAffinityPanel(page: Page, issueId: number, title: string) {
  await gotoRollPage(page)
  await dismissRollNudgeIfPresent(page)
  await openRollCandidates(page)
  await rollPoolThreadByTitle(page, title).click()
  await page
    .getByTestId('roll-candidate-actions-modal')
    .getByRole('button', { name: 'Read in the reader' })
    .click()
  const panel = page.getByTestId('issue-affinity-panel')
  await expect(panel).toBeVisible()
  await expect(panel).toContainText('Predicted rating:')
  await expect(panel.getByRole('button')).toHaveCount(0)
  return { panel, affinityPath: `/api/v2/issues/${issueId}/affinity` }
}

test('ready estimate renders automatically with matching evidence (#7023)', async ({
  authenticatedPage,
}) => {
  const page = authenticatedPage
  await page.setViewportSize({ width: 1760, height: 900 })

  // Mirror the #7054 DB fixture shape at HTTP level: writer-rated history
  // (5, 5, 4) plus one bare rated issue (3) with no creator evidence, so
  // the personal mean is 4.25 and the writer effect is nonzero.
  await seedThread(page, {
    title: 'Affinity History Writer',
    issueCount: 3,
    credits: WRITER_CREDIT,
    ratings: [5, 5, 4],
  })
  await seedThread(page, {
    title: 'Affinity History Bare',
    issueCount: 1,
    credits: [],
    ratings: [3],
  })
  const target = await seedThread(page, {
    title: 'Affinity Target Ready',
    issueCount: 2,
    credits: WRITER_CREDIT,
  })
  const targetIssueId = target.issueIds[0]

  const before = await fetchAffinity(page, targetIssueId)
  expect(before.status).toBe('ready')
  expect(before.estimate).not.toBeNull()
  expect(before.estimate!).toBeCloseTo(4.3636, 3)
  expect(before.contributions).toHaveLength(1)
  expect(before.contributions[0].display_label).toBe('Writer One')

  const ledger = startRequestLedger(page)
  const { panel, affinityPath } = await openAffinityPanel(
    page,
    targetIssueId,
    'Affinity Target Ready',
  )

  await expect(panel).toContainText('4.5 / 5')
  await expect(panel).toContainText('your average 4.5')
  await expect(panel).toContainText('3 matching rated comics · writer')
  await expect.poll(() => ledger.count('GET', affinityPath)).toBe(1)
})

test('insufficient_history shows the default estimate for a fresh reader (#7023)', async ({
  authenticatedPage,
}) => {
  const page = authenticatedPage
  await page.setViewportSize({ width: 390, height: 900 })

  const target = await seedThread(page, {
    title: 'Affinity Target Fresh',
    issueCount: 2,
    credits: WRITER_CREDIT,
  })
  const targetIssueId = target.issueIds[0]
  expect((await fetchAffinity(page, targetIssueId)).status).toBe('insufficient_history')

  const ledger = startRequestLedger(page)
  const { panel, affinityPath } = await openAffinityPanel(
    page,
    targetIssueId,
    'Affinity Target Fresh',
  )
  await expect(panel).toContainText('3.5 / 5')
  await expect(panel).toContainText('Default estimate')
  expect(await panel.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
  await expect.poll(() => ledger.count('GET', affinityPath)).toBe(1)
})

test('insufficient_evidence shows default when matching history is below the floor (#7023)', async ({
  authenticatedPage,
}) => {
  const page = authenticatedPage
  await page.setViewportSize({ width: 1760, height: 900 })

  // Two matching rated issues are below the server's matching-evidence
  // floor (3), so the typed insufficient_evidence state selects a default instead
  // of an estimate even though the writer is known.
  await seedThread(page, {
    title: 'Affinity Sparse Writer',
    issueCount: 2,
    credits: WRITER_CREDIT,
    ratings: [5, 4],
  })
  const target = await seedThread(page, {
    title: 'Affinity Target Sparse',
    issueCount: 2,
    credits: WRITER_CREDIT,
  })
  const targetIssueId = target.issueIds[0]
  expect((await fetchAffinity(page, targetIssueId)).status).toBe('insufficient_evidence')

  const { panel } = await openAffinityPanel(
    page,
    targetIssueId,
    'Affinity Target Sparse',
  )
  await expect(panel).toContainText('3.5 / 5')
  await expect(panel).toContainText('Default estimate')
})

test('over-bounds 422 renders the unavailability without retry (#7023)', async ({
  authenticatedPage,
  allowExpectedBrowserFailures,
}) => {
  const page = authenticatedPage
  await page.setViewportSize({ width: 1760, height: 900 })
  allowExpectedBrowserFailures.allow({ category: 'console', message: '422' })
  allowExpectedBrowserFailures.allow({ category: 'console', message: 'affinity' })

  const target = await seedThread(page, {
    title: 'Affinity Target Bounds',
    issueCount: 2,
    credits: WRITER_CREDIT,
  })
  const targetIssueId = target.issueIds[0]

  // The real 422 needs >100k rated history rows; fulfill that one
  // response at the browser boundary and keep every other read real.
  await page.route(`**/api/v2/issues/${targetIssueId}/affinity`, async (route) => {
    await route.fulfill({
      status: 422,
      contentType: 'application/json',
      body: JSON.stringify({ detail: 'affinity history exceeds supported bounds' }),
    })
  })

  const { panel } = await openAffinityPanel(
    page,
    targetIssueId,
    'Affinity Target Bounds',
  )
  await expect(panel).toContainText('Unavailable')
  await expect(panel.getByRole('button', { name: 'Retry estimate' })).toHaveCount(0)
})
