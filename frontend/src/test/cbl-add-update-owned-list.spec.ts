/**
 * #4023 browser acceptance: a reviewed CBL source commits into the reader's
 * canonical, source-linked Reading List. The first Add creates the owned list;
 * reopening restores the committed customization from the server; a second
 * Update targets the same list ID with a list-version guard. Cancel never
 * writes. Backend transaction/persistence behavior belongs to #4022's real
 * Postgres suite; this spec proves the browser contract and wire shape.
 */
import { expect, test } from './fixtures'
import { installAuthenticatedInitScript } from './authInitScript'

import {
  CONTENT_HASH,
  LIST_ID,
  REVISION_SHA,
  SOURCE_ID,
  installCblRoutes,
  installOwnedListSubresourceRoutes,
  preview,
  reopenSource,
  source,
  type CommitPayload,
} from './cbl-add-update-owned-list.fixtures'


test.describe('CBL add/update into an owned Reading List', () => {
  test('first add and second update keep one list ID, saved choices and no cancel writes', async ({
    authenticatedPage: page,
    allowExpectedBrowserFailures,
  }) => {
    const commits: CommitPayload[] = []
    // A Reading List with no reversible replacement answers 404; the app
    // handles it as "no Undo available" and the browser health check sees it.
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: '/v2/reading-lists/900/replacement-snapshots/latest',
    })
    await installCblRoutes(page, commits)

    await page.goto('/cbl-sources?list=42')
    await expect(
      page.getByTestId('cbl-source-detail').getByRole('heading', { name: 'Ultimate Universe' }),
    ).toBeVisible()

    // Explicit confirmation boundary: cancel writes nothing.
    await page.getByRole('button', { name: 'Add to my reading lists' }).click()
    await expect(page.getByRole('heading', { name: 'Add to my reading lists?' })).toBeVisible()
    await expect(
      page.getByText(/Add Ultimate Universe to a new Reading List you own/),
    ).toBeVisible()
    await page.getByRole('button', { name: 'Cancel' }).click()
    expect(commits).toHaveLength(0)

    // Uncheck one issue so the committed selection is a real customization.
    await page.getByRole('button', { name: 'Customize' }).click()
    await page.getByRole('button', { name: 'Show issues for Ultimate Spider-Man' }).click()
    const firstIssue = page.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #1' })
    await firstIssue.uncheck()
    await expect(firstIssue).not.toBeChecked()

    await page.getByRole('button', { name: 'Add to my reading lists' }).click()
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Add to my reading lists' })
      .click()
    await expect(page).toHaveURL(/\/reading-lists\/900$/)
    // Let the Reading List page commit before reopening: a same-tick goBack
    // would keep the CBL page mounted and its local customization state alive.
    await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
    expect(commits).toHaveLength(1)
    expect(commits[0].content_hash).toBe(CONTENT_HASH)
    expect(commits[0].revision_sha).toBe(REVISION_SHA)
    expect(commits[0].entry_decisions).toEqual({ '101': 'exclude' })
    expect(commits[0].list_version).toBeUndefined()

    // Reopen the same CBL: the linked owned list ID and saved choice return.
    await reopenSource(page)
    await expect(page.getByTestId('cbl-owned-list')).toContainText(
      'Previously added. Linked to your Reading List.',
    )
    // Reopening can restore the customization panel already expanded.
    const customizeToggle = page.getByRole('button', { name: /^(Customize|Hide customization)$/ })
    if ((await customizeToggle.getAttribute('aria-expanded')) !== 'true') {
      await customizeToggle.click()
    }
    await page.getByRole('button', { name: 'Show issues for Ultimate Spider-Man' }).click()
    const restored = page.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #1' })
    await expect(restored).not.toBeChecked()
    // The read/rating history shown for the second issue is unchanged.
    await expect(page.getByText('Already in ComicPile · read')).toBeVisible()

    // A second update targets the same canonical list with a version guard.
    await page.getByRole('button', { name: 'Update this Reading List' }).click()
    await expect(page.getByRole('heading', { name: 'Update this Reading List?' })).toBeVisible()
    await expect(page.getByRole('dialog')).toContainText('Update “Ultimate Universe”')
    await expect(page.getByRole('dialog')).not.toContainText('Reading List #')
    await page.getByRole('button', { name: 'Cancel' }).click()
    expect(commits).toHaveLength(1)

    await page.getByRole('button', { name: 'Update this Reading List' }).click()
    await page.getByRole('button', { name: 'Update Reading List' }).click()
    await expect(page).toHaveURL(/\/reading-lists\/900$/)
    expect(commits).toHaveLength(2)
    expect(commits[1].list_version).toBe(1)
    expect(commits[1].idempotency_key).toBeTruthy()
    expect(commits[1].entry_decisions).toEqual(commits[0].entry_decisions)
  })

  test('reopen shows stale-preview explanation and preserves per-series graph decisions', async ({
    authenticatedPage: page,
    allowExpectedBrowserFailures,
  }) => {
    const commits: CommitPayload[] = []
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: '/v2/reading-lists/900/replacement-snapshots/latest',
    })
    const overlap = {
      overlap_id: 'provider-series:comicvine:4000|provider-series:comicvine:5000',
      continuing_series: {
        comicvine_volume_id: '4000',
        series_name: 'Ultimate Spider-Man',
        year: 2000,
      },
      waiting_series: {
        comicvine_volume_id: '5000',
        series_name: 'Ultimates',
        year: 2002,
      },
      question: 'Should Ultimate Spider-Man continue while Ultimates waits?',
      blocked_issue_ids: [11],
      choices: [
        {
          choice: 'protect_order' as const,
          label: 'Ultimates waits; Ultimate Spider-Man continues',
          detail: 'Keeps the original reading order.',
          rollable_issue_ids: [11],
          waiting_issue_ids: [],
          series: [],
        },
        {
          choice: 'continue_series' as const,
          label: 'Continue Ultimate Spider-Man',
          detail: 'Lets the continuing series roll.',
          rollable_issue_ids: [11, 12],
          waiting_issue_ids: [],
          series: [],
        },
      ],
      selected_choice: null,
    }
    const graphPreview = {
      source_list_id: SOURCE_ID,
      content_hash: CONTENT_HASH,
      revision_sha: REVISION_SHA,
      series: [],
      overlaps: [overlap],
      issues: [],
      rollable_issue_ids: [11],
      waiting_issue_ids: [],
      cycle_errors: [],
    }

    await page.route(/\/api\/v2\/cblSources(?:\?|$)/, (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          scope: 'folder',
          folder: '',
          query: null,
          breadcrumbs: [{ name: 'All shared reading lists', path: '' }],
          folders: [],
          items: [source],
          page: 1,
          page_size: 50,
          total: 1,
          catalog_total: 1,
          total_pages: 1,
          has_next: false,
          has_previous: false,
        }),
      }),
    )
    await page.route(/\/api\/v2\/cblSources\/42(?:\?|$)/, (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ...source,
          source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel/Ultimate.cbl',
          entries_total: 2,
          entries_offset: 0,
          entries_limit: 200,
          entries: preview.entries.map((entry) => ({
            position: entry.cbl_position,
            series_name: entry.series_name,
            issue_number: entry.issue_number,
            volume_year: null,
            publication_year: null,
            comicvine_issue_id: entry.comicvine_issue_id,
            comicvine_volume_id: null,
          })),
        }),
      }),
    )
    await page.route(/\/api\/v2\/cblSources\/42\/adoptionPreview(?:\?|$)/, (route) =>
      route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(preview) }),
    )
    await page.route(/\/api\/v2\/cblSources\/42\/readingListRelationships(?:\?|$)/, (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          source_id: SOURCE_ID,
          source_revision_sha: REVISION_SHA,
          source_occurrence_count: 2,
          relationships: [],
        }),
      }),
    )
    await page.route(/\/api\/v2\/cblSources\/42:previewReadingGraph(?:\?|$)/, (route) =>
      route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(graphPreview) }),
    )
    await page.route(/\/api\/v2\/reading-lists\/42\/adoption-commits(?:\?|$)/, async (route) => {
      // SAFETY: Playwright route body is the JSON sent by the app under test.
      const payload = route.request().postDataJSON() as CommitPayload & {
        overlap_decisions?: Array<{ overlap_id: string; choice: string }>
      }
      commits.push(payload)
      await route.fulfill({
        status: 201,
        contentType: 'application/json',
        body: JSON.stringify({
          id: LIST_ID,
          user_id: 1,
          name: source.name,
          ordering_mode: 'informational',
          lanes: {},
          nodes: {},
          created_at: '2026-11-28T00:00:00Z',
          updated_at: '2026-11-28T00:00:00Z',
          custom_cbl_list_id: LIST_ID,
          list_version: 1,
          reused_positions: [],
          created_positions: [],
          excluded_positions: [],
          unresolved_positions: [],
          selections: { entry_decisions: payload.entry_decisions, series_overrides: {} },
          overlap_decisions: payload.overlap_decisions ?? [],
        }),
      })
    })

    let staleDetail = false
    await page.route(/\/api\/v2\/reading-lists\/900(?:\?|$)/, (route) => {
      const last = commits.at(-1)
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          id: LIST_ID,
          user_id: 1,
          name: source.name,
          description: null,
          mode: 'strict',
          issue_count: 2,
          entries: [],
          created_at: '2026-11-28T00:00:00Z',
          updated_at: '2026-11-28T00:00:00Z',
          list_version: 1,
          source_content_hash: staleDetail ? 'stale-hash' : CONTENT_HASH,
          source_revision_sha: staleDetail ? 'stale-rev' : REVISION_SHA,
          selections: last
            ? { entry_decisions: last.entry_decisions, series_overrides: {} }
            : null,
          // A linked update sends none, and the server keeps the saved answers (#7276).
          overlap_decisions: commits[0]?.overlap_decisions ?? [],
        }),
      })
    })

    await installOwnedListSubresourceRoutes(page)
    await page.goto('/cbl-sources?list=42')
    await expect(
      page.getByTestId('cbl-source-detail').getByRole('heading', { name: 'Ultimate Universe' }),
    ).toBeVisible()

    await page.getByRole('button', { name: 'Add to my reading lists' }).click()
    const graphDialog = page.getByTestId('reading-graph-overlap-dialog')
    await expect(graphDialog).toBeVisible()
    await graphDialog.getByRole('radio', { name: /Continue Ultimate Spider-Man/ }).click()
    await graphDialog.getByRole('button', { name: 'Use these choices' }).click()
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Add to my reading lists' })
      .click()
    await expect(page).toHaveURL(/\/reading-lists\/900$/)
    // Let the Reading List page commit before reopening: a same-tick goBack
    // would keep the CBL page mounted and its local customization state alive.
    await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
    expect(commits).toHaveLength(1)
    expect(commits[0].overlap_decisions).toEqual([
      {
        overlap_id: 'provider-series:comicvine:4000|provider-series:comicvine:5000',
        choice: 'continue_series',
      },
    ])

    // Reopen with the same source fingerprint: the saved overlap decision is restored.
    await reopenSource(page)
    await expect(page.getByTestId('cbl-owned-list')).toContainText(
      'Previously added. Linked to your Reading List.',
    )
    // A saved list keeps its overlap answers on the list itself, so this page no
    // longer offers to re-answer them (#7276). The update sends none, and the
    // server keeps the saved ones.
    await page.getByRole('button', { name: 'Update this Reading List' }).click()
    await page.getByRole('dialog').getByRole('button', { name: 'Update Reading List' }).click()
    await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
    expect(commits).toHaveLength(2)
    expect(commits[1].overlap_decisions).toEqual([])
    await reopenSource(page)
    await expect(page.getByTestId('cbl-owned-list')).toBeVisible()
    await expect(page.getByTestId('reading-graph-summary')).toHaveCount(0)

    // A changed source fingerprint must explain why the preview is stale.
    // The first round trip refetches the detail; the restore effect still sees
    // the cached matching fingerprint, so a second round trip surfaces the
    // stale review from the refreshed cache.
    staleDetail = true
    for (let roundTrip = 0; roundTrip < 2; roundTrip += 1) {
      await page.goForward()
      await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
      await reopenSource(page)
    }
    await expect(
      page.getByText(
        'This source or its Reading List changed after you reviewed it. Refresh the preview before adding it again.',
      ),
    ).toBeVisible()
  })

  test('source detail surfaces an existing exact list relationship without writing (#6946)', async ({
    authenticatedPage: page,
    allowExpectedBrowserFailures,
  }) => {
    const commits: CommitPayload[] = []
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: '/v2/reading-lists/900/replacement-snapshots/latest',
    })
    await installCblRoutes(page, commits, {
      source_id: SOURCE_ID,
      source_revision_sha: REVISION_SHA,
      source_occurrence_count: 2,
      relationships: [
        {
          definition_id: 700,
          reading_list_id: LIST_ID,
          reading_list_name: 'Ultimate Universe (mine)',
          relationship: 'exact',
          occurrence_status: 'exact',
          list_occurrence_count: 2,
          source_occurrence_count: 2,
          ordered_common_occurrence_count: 2,
          list_only_occurrence_count: 0,
          source_only_occurrence_count: 0,
          repeated_list_occurrence_count: 0,
          repeated_source_occurrence_count: 0,
          list_unresolved_occurrence_count: 0,
          source_unresolved_occurrence_count: 0,
          explicitly_linked: false,
          source_link_status: 'unlinked',
        },
      ],
    })

    await page.goto('/cbl-sources?list=42')
    const relationships = page.getByTestId('cbl-source-relationships')
    await expect(relationships).toContainText('Your existing lists')
    await expect(relationships).toContainText('Exact match')
    await expect(relationships).toContainText('2 shared in order')
    await expect(
      relationships.getByRole('link', { name: 'Ultimate Universe (mine)' }),
    ).toHaveAttribute('href', `/reading-lists/${LIST_ID}`)
    // Surfacing relationships is read-only: no adoption commit was written.
    expect(commits).toHaveLength(0)
  })

  test('a lost commit response recovers by replaying the frozen payload to the one list (#7110)', async ({
    authenticatedPage: page,
    allowExpectedBrowserFailures,
  }) => {
    const commits: CommitPayload[] = []
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: '/v2/reading-lists/900/replacement-snapshots/latest',
    })
    // The aborted first attempt is the simulated lost response; its console
    // and request-failure noise are the scenario under test, not defects.
    allowExpectedBrowserFailures.allow({ category: 'console', message: 'adoption-commits' })
    allowExpectedBrowserFailures.allow({ category: 'requestfailed', message: 'adoption-commits' })
    await installCblRoutes(page, commits, undefined, { loseFirstCommitResponse: true })

    await page.goto('/cbl-sources?list=42')
    await expect(
      page.getByTestId('cbl-source-detail').getByRole('heading', { name: 'Ultimate Universe' }),
    ).toBeVisible()

    await page.getByRole('button', { name: 'Customize' }).click()
    await page.getByRole('button', { name: 'Show issues for Ultimate Spider-Man' }).click()
    const firstIssue = page.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #1' })
    await firstIssue.uncheck()

    await page.getByRole('button', { name: 'Add to my reading lists' }).click()
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Add to my reading lists' })
      .click()
    // Recovery replays the frozen request and lands on the one canonical list.
    await expect(page).toHaveURL(/\/reading-lists\/900$/)
    await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
    expect(commits).toHaveLength(2)
    expect(commits[1]).toEqual(commits[0])
    expect(commits[0].idempotency_key).toBeTruthy()
    expect(commits[0].entry_decisions).toEqual({ '101': 'exclude' })
    expect(commits[0].content_hash).toBe(CONTENT_HASH)
    expect(commits[0].revision_sha).toBe(REVISION_SHA)

    // Reopening the source shows the single linked list, not a second add.
    await reopenSource(page)
    await expect(page.getByTestId('cbl-owned-list')).toContainText(
      'Previously added. Linked to your Reading List.',
    )
  })
})


test('a lost adoption response remains recoverable by explicit exact retry after reload', async ({
  page, allowExpectedBrowserFailures,
}) => {
  await installAuthenticatedInitScript(page, 'test-reader')
  await page.route('**/api/**', route => {
    const path = new URL(route.request().url()).pathname
    if (path.endsWith('/auth/me')) return route.fulfill({ json: { id: 13, username: 'reader' } })
    if (path.endsWith('/auth/refresh')) return route.fulfill({ json: { access_token: 'test-reader' } })
    if (path.endsWith('/auth/csrf')) return route.fulfill({ json: { csrf_token: 'fixture' } })
    return route.fulfill({ json: { items: [], total: 0 } })
  })
  allowExpectedBrowserFailures.allow({ category: 'console', message: 'adoption-commits' })
  allowExpectedBrowserFailures.allow({ category: 'requestfailed', message: 'adoption-commits' })
  allowExpectedBrowserFailures.allow({ category: 'console', message: 'replacement-snapshots/latest' })
  const commits: CommitPayload[] = []
  await installCblRoutes(page, commits)
  const requests: string[] = []
  await page.route('**/reading-lists/42/adoption-commits', route => {
    requests.push(route.request().postData() ?? '')
    if (requests.length === 1) return route.fulfill({ status: 504, json: { detail: 'Gateway timed out' } })
    if (requests.length === 2) return route.fulfill({ status: 503, json: { detail: 'Request timed out' } })
    return route.fallback()
  })
  await page.goto('/cbl-sources?list=42')
  const button = (name: string) => page.getByRole('button', { name, exact: true })
  await button('Customize').click()
  await button('Show issues for Ultimate Spider-Man').click()
  const issue = page.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #1' })
  await issue.uncheck()
  await button('Add to my reading lists').click()
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Add to my reading lists', exact: true })
    .click()
  await expect(button('Retry original save')).toBeVisible()
  await issue.check()
  await page.reload()
  await expect(button('Retry original save')).toBeVisible()
  expect(requests).toHaveLength(2)
  await expect(button('Add to my reading lists')).toBeDisabled()
  await button('Retry original save').click()
  await expect(page).toHaveURL(/\/reading-lists\/900$/)
  expect(requests).toHaveLength(3)
  expect(new Set(requests).size).toBe(1)
  expect(commits).toHaveLength(1)
  expect(commits[0]?.entry_decisions).toEqual({ '101': 'exclude' })
})
