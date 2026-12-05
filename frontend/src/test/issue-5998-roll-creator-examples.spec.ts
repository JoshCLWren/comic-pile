/**
 * Issue #5998: personal creator ratings and highest-rated comics in Roll
 * details.
 *
 * Acceptance contract (from the issue): the reader must be able to see what
 * they rated on other comics by the selected comic's credited creators and
 * click through for more details, directly in the Roll reading experience.
 *
 * This spec owns the parts only a real browser can prove:
 * 1. The selected Roll comic shows readable credited creator metrics:
 *    stable creator name, confirmed roles, personal average /5, rated sample
 *    size and read-unrated counts, without blocking the primary roll/rating
 *    actions.
 * 2. "Other comics you rated" expands on demand — no creator-detail request
 *    exists before the click — and lists the reader's highest-rated other
 *    issues with cover, title + issue number, individual effective rating and
 *    an exact-issue details link.
 * 3. "Show collaboration on this issue" expands on demand and shows the shared
 *    personal rating/count for creators who actually worked on the selected
 *    comic, while a pair outside the comic's credits never appears.
 * 4. Expanding analytics issues no roll, read, rate or queue write: the
 *    pending Roll identity and selected comic stay untouched.
 * 5. The same expansion stays readable and inside the viewport on a phone.
 *
 * The roll, thread and issue stay real; ComicVine-backed layers (issue
 * intelligence, creator summaries, creator detail, team chemistry, issue
 * cards) are fulfilled at the network layer exactly as the Roll page consumes
 * them, matching `issue-2544-roll-back-button.spec.ts`.
 */
import { expect, type Page } from '@playwright/test'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import { test } from './fixtures'
import { createThread, getFirstIssueId, gotoQueue, gotoRollPage, SELECTORS } from './helpers'

const DESKTOP_VIEWPORT = { width: 1280, height: 900 }
const PHONE_VIEWPORT = { width: 390, height: 844 }

/** Small opaque SVG so the example covers never hit the image optimizer. */
const COVER_DATA_URI = (() => {
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600"><rect width="400" height="600" fill="#111"/></svg>'
  return `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`
})()

const CREATOR_DETAIL_PATH = 'v2/creators/creator'
const TEAM_CHEMISTRY_PATH = 'v2/creators/team-chemistry'
const SUMMARIES_PATH = 'v2/creators/summaries'
const CARDS_PATH = 'v2/issues/cards'

function intelligencePayload(): ComicVineIssueIntelligence {
  return {
    comicvine_issue_id: '4242',
    comicvine_url: null,
    series_name: 'Roll Creator Analytics',
    series_id: 7,
    issue_number: '1',
    name: 'Roll Creator Analytics #1',
    description: null,
    image_url: null,
    cover_date: null,
    store_date: null,
    creators: [
      { creator_id: 800, name: 'Top Rated', roles: ['writer'] },
      { creator_id: 801, name: 'Second Eye', roles: ['penciler'] },
    ],
    story_arcs: [],
  }
}

function summariesPayload() {
  return {
    summaries: {
      'creator:800': {
        canonical_creator_key: 'creator:800',
        display_name: 'Top Rated',
        normalized_roles: ['writer'],
        average_rating: 4.5,
        ratings_count: 4,
        read_unrated_count: 2,
        upcoming_count: 0,
      },
      'creator:801': {
        canonical_creator_key: 'creator:801',
        display_name: 'Second Eye',
        normalized_roles: ['penciler'],
        average_rating: 3.9,
        ratings_count: 3,
        read_unrated_count: 0,
        upcoming_count: 1,
      },
    },
    coverage: {
      rated_issues_total: 7,
      rated_issues_with_creator_metadata: 7,
      ratings_complete: true,
      read_unrated_issues_total: 2,
      read_unrated_issues_with_creator_metadata: 2,
      read_unrated_complete: true,
      unread_issues_total: 1,
      unread_issues_with_creator_metadata: 1,
      upcoming_complete: true,
    },
  }
}

function creatorDetailPayload() {
  return {
    summary: {
      canonical_creator_key: 'creator:800',
      display_name: 'Top Rated',
      normalized_roles: ['writer'],
      average_rating: 4.5,
      ratings_count: 4,
      read_unrated_count: 2,
      upcoming_count: 0,
    },
    coverage: {
      rated_issues_total: 4,
      rated_issues_with_creator_metadata: 4,
      ratings_complete: true,
      read_unrated_issues_total: 2,
      read_unrated_issues_with_creator_metadata: 2,
      read_unrated_complete: true,
      unread_issues_total: 0,
      unread_issues_with_creator_metadata: 0,
      upcoming_complete: true,
    },
    role_stats: [],
    series_groups: [],
    series_groups_total: 0,
    series_groups_complete: true,
    rated_issues: [],
    rated_population_scope: 'headline_roles_only',
    headline_roles: ['writer'],
    read_unrated_issues: [],
    upcoming_issues: [],
    next_cursor: null,
    rating_distribution: null,
    insights: {
      min_series_sample: 3,
      series_sample_met: false,
      series_message: null,
      excluded_incomplete_series_count: 0,
      individual_issue_limit: 6,
      individual_issues_combined: true,
      strongest_series: null,
      weakest_series: null,
      most_rated_series: null,
      // Ordered highest-rated over the eligible population; neither entry is
      // the selected Roll issue.
      highest_rated_issues: [
        { issue_id: 5001, issue_number: '3', thread_id: 9001, thread_title: 'Other Saga A', effective_rating: 5.0, roles: ['writer'], sort_key: '5001' },
        { issue_id: 5002, issue_number: '17', thread_id: 9002, thread_title: 'Other Saga B', effective_rating: 4.5, roles: ['writer'], sort_key: '5002' },
      ],
      lowest_rated_issues: [],
    },
  }
}

function cardsPayload() {
  return {
    items: [
      { issue_id: 5001, thread_id: 9001, thread_title: 'Other Saga A', issue_number: '3', status: 'read', rating: 5, cover_image_url: COVER_DATA_URI },
      { issue_id: 5002, thread_id: 9002, thread_title: 'Other Saga B', issue_number: '17', status: 'read', rating: 4.5, cover_image_url: COVER_DATA_URI },
    ],
  }
}

function teamChemistryPayload() {
  return {
    pairs: [
      {
        pair_key: 'creator:800|creator:801',
        creators: [
          {
            canonical_creator_key: 'creator:800',
            display_name: 'Top Rated',
            roles: ['writer'],
            baseline_rated_count: 4,
            baseline_average_rating: 4.5,
            difference_from_baseline: 0.1,
          },
          {
            canonical_creator_key: 'creator:801',
            display_name: 'Second Eye',
            roles: ['penciler'],
            baseline_rated_count: 3,
            baseline_average_rating: 3.9,
            difference_from_baseline: 0.2,
          },
        ],
        shared_rated_issue_count: 6,
        shared_average_rating: 4.1,
        shared_median_rating: 4.0,
        shared_rating_distribution: {},
        shared_series: [],
        shared_issue_refs: [],
        max_shared_issue_refs: 10,
      },
      {
        // Decoy: this creator never worked on the selected comic, so the
        // collaboration panel must not claim the association.
        pair_key: 'creator:800|creator:999',
        creators: [
          {
            canonical_creator_key: 'creator:800',
            display_name: 'Top Rated',
            roles: ['writer'],
            baseline_rated_count: 4,
            baseline_average_rating: 4.5,
            difference_from_baseline: 0.1,
          },
          {
            canonical_creator_key: 'creator:999',
            display_name: 'Decoy Creator',
            roles: ['inker'],
            baseline_rated_count: 9,
            baseline_average_rating: 5.0,
            difference_from_baseline: 0.0,
          },
        ],
        shared_rated_issue_count: 12,
        shared_average_rating: 5.0,
        shared_median_rating: 5.0,
        shared_rating_distribution: {},
        shared_series: [],
        shared_issue_refs: [],
        max_shared_issue_refs: 10,
      },
    ],
    pairs_total: 2,
    min_shared_team_sample: 3,
    max_ranked_pairs: 25,
    coverage: null,
  }
}

async function installCreatorRoutes(page: Page): Promise<void> {
  await page.route(`**/${SUMMARIES_PATH}*`, (route) =>
    route.fulfill({ json: summariesPayload() }),
  )
  await page.route(`**/${CREATOR_DETAIL_PATH}*`, (route) =>
    route.fulfill({ json: creatorDetailPayload() }),
  )
  await page.route(`**/${TEAM_CHEMISTRY_PATH}*`, (route) =>
    route.fulfill({ json: teamChemistryPayload() }),
  )
  await page.route(`**/${CARDS_PATH}*`, (route) =>
    route.fulfill({ json: cardsPayload() }),
  )
}

async function installRollRoutes(page: Page): Promise<void> {
  const intelligence = intelligencePayload()
  await page.route('**/v1/issues/*/comicvine', (route) =>
    route.fulfill({ json: intelligence }),
  )
  await page.route('**/v2/issues/*/comicvine', (route) =>
    route.fulfill({ json: intelligence }),
  )
  await page.route('**/v2/comicvine/issues/*/identity', (route) =>
    route.fulfill({
      json: {
        issue_id: 1,
        thread_id: 1,
        thread_title: 'Roll Creator Analytics',
        has_confirmed_identity: true,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }),
  )
}

/** Count state-mutating POSTs (roll, read, rate) — analytics never write. */
function trackStateMutations(page: Page) {
  let mutations = 0
  page.on('request', (request) => {
    if (request.method() !== 'POST') return
    let pathname = ''
    try {
      pathname = new URL(request.url()).pathname
    } catch {
      return
    }
    if (pathname.includes('/roll/') || pathname.includes('/reading-sessions')) {
      mutations += 1
    }
  })
  return { count: () => mutations }
}

async function rollIntoRatingView(page: Page): Promise<void> {
  await gotoRollPage(page)
  await page.locator('#main-die-3d').click()
  await expect(page.locator('#rating-input')).toBeVisible({ timeout: 20000 })
}

test.describe('issue #5998: Roll creator analytics', () => {
  test('credited creator metrics and on-demand rated examples stay readable on desktop', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize(DESKTOP_VIEWPORT)

    const thread = await createThread(page, {
      title: 'Roll Creator Analytics',
      issues_remaining: 1,
      total_issues: 1,
    })
    const selectedIssueId = await getFirstIssueId(page, thread.id)
    expect(selectedIssueId).toBeGreaterThan(0)

    let detailRequests = 0
    page.on('request', (request) => {
      if (request.method() === 'GET' && request.url().includes(CREATOR_DETAIL_PATH)) {
        detailRequests += 1
      }
    })
    let chemistryRequests = 0
    page.on('request', (request) => {
      if (request.method() === 'GET' && request.url().includes(TEAM_CHEMISTRY_PATH)) {
        chemistryRequests += 1
      }
    })

    await installRollRoutes(page)
    await installCreatorRoutes(page)
    await rollIntoRatingView(page)

    // 1. Credited creator metrics are readable in the rating workspace.
    const writerRow = page.locator('[data-testid="creator-row"]', { hasText: 'Top Rated' })
    await expect(writerRow).toContainText('writer')
    await expect(writerRow.getByLabel(/Average rating 4\.5 out of 5 from 4 ratings/)).toBeVisible()
    await expect(writerRow.getByText('4 rated')).toBeVisible()
    await expect(writerRow.getByText('2 read, unrated')).toBeVisible()
    const artistRow = page.locator('[data-testid="creator-row"]', { hasText: 'Second Eye' })
    await expect(artistRow).toContainText('penciler')
    await expect(artistRow.getByText('1 unread')).toBeVisible()

    // Names link to the canonical creator detail route.
    await expect(
      writerRow.getByRole('link', { name: 'View creator Top Rated' }),
    ).toHaveAttribute('href', '/creators/creator%3A800')

    // 2. No creator-detail fetch exists before the expansion is requested.
    expect(detailRequests).toBe(0)

    // 3. Expanding "Other comics you rated" loads exactly one bounded detail
    //    page and lists the reader's highest-rated other issues.
    await page.getByRole('button', { name: 'Show other comics rated by Top Rated' }).click()
    await expect(page.getByText('Other Saga A #3')).toBeVisible()
    await expect(page.getByText('Other Saga B #17')).toBeVisible()
    expect(detailRequests).toBe(1)

    const exampleRow = page.locator('li', { hasText: 'Other Saga A #3' }).first()
    await expect(exampleRow.getByLabel('Rated 5 out of 5')).toBeVisible()
    await expect(exampleRow.getByRole('link', { name: 'Open details' })).toHaveAttribute(
      'href',
      '/thread/9001?issue=5001#issue-5001',
    )
    // The selected Roll issue is never listed as its own example.
    const examplesList = page.getByRole('list', { name: 'Highest rated other comics by this creator' })
    await expect(examplesList).toBeVisible()
    await expect(examplesList.getByText('Roll Creator Analytics')).toHaveCount(0)

    // 4. Collaboration insight loads on demand for creators on this comic,
    //    and never for a creator outside its credits.
    expect(chemistryRequests).toBe(0)
    await page.getByRole('button', { name: 'Show collaboration on this issue' }).click()
    await expect(page.getByText('Top Rated + Second Eye')).toBeVisible()
    await expect(page.getByText(/6 shared rated issues/)).toBeVisible()
    await expect(page.getByText(/4\.1 avg/)).toBeVisible()
    await expect(page.getByText('Top Rated + Decoy Creator')).toHaveCount(0)
    expect(chemistryRequests).toBe(1)

    // 5. The primary Roll workflow keeps its hierarchy and stays usable.
    await expect(page.locator('#rating-input')).toBeVisible()
  })

  test('on-demand examples issue no state writes and stay readable on a phone', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize(PHONE_VIEWPORT)

    const thread = await createThread(page, {
      title: 'Roll Creator Analytics',
      issues_remaining: 1,
      total_issues: 1,
    })
    await getFirstIssueId(page, thread.id)

    await installRollRoutes(page)
    await installCreatorRoutes(page)
    await rollIntoRatingView(page)

    const mutations = trackStateMutations(page)

    await page.getByRole('button', { name: 'Show other comics rated by Top Rated' }).click()
    await expect(page.getByText('Other Saga B #17')).toBeVisible()
    await page.getByRole('button', { name: 'Show collaboration on this issue' }).click()
    await expect(page.getByText('Top Rated + Second Eye')).toBeVisible()

    // Expanding analytics performs no roll/read/rate write.
    expect(mutations.count()).toBe(0)

    // The expansion stays inside the phone viewport with no horizontal scroll.
    const overflow = await page.evaluate(() => ({
      scrollWidth: document.documentElement.scrollWidth,
      clientWidth: document.documentElement.clientWidth,
    }))
    expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)

    // The primary rating action remains reachable below the analytics.
    await expect(page.locator('#rating-input')).toBeVisible()
  })

  test('the manual direct-read entry point shows the same creator analytics', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize(DESKTOP_VIEWPORT)

    const title = 'Direct Read Creators'
    await createThread(page, {
      title,
      issues_remaining: 1,
      total_issues: 1,
    })

    let detailRequests = 0
    page.on('request', (request) => {
      if (request.method() === 'GET' && request.url().includes(CREATOR_DETAIL_PATH)) {
        detailRequests += 1
      }
    })

    await installRollRoutes(page)
    await installCreatorRoutes(page)
    await gotoQueue(page)

    const row = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: title })
    await row.getByRole('button', { name: 'Read & Rate', exact: true }).click()
    const panel = page.getByTestId('direct-read-issue-panel')
    await expect(panel).toBeVisible()

    // The same creator context appears on the manual exact-issue surface.
    const writerRow = panel.locator('[data-testid="creator-row"]', { hasText: 'Top Rated' })
    await expect(writerRow).toContainText('writer')
    await expect(writerRow.getByLabel(/Average rating 4\.5 out of 5 from 4 ratings/)).toBeVisible()

    expect(detailRequests).toBe(0)
    await panel.getByRole('button', { name: 'Show other comics rated by Top Rated' }).click()
    await expect(panel.getByText('Other Saga A #3')).toBeVisible()
    expect(detailRequests).toBe(1)
  })
})