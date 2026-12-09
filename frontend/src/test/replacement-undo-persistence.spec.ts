import { test, expect } from './fixtures'
import { createThread, getAuthToken } from './helpers'

/**
 * #6534: replacement-undo-persistence
 *
 * Tests that the "Undo last save" affordance persists correctly when:
 * 1. A user commits a replacement in the CBL replace review
 * 2. Leaves the editor and returns (navigation away and back)
 * 3. Reloads the editor page
 *
 * In all cases, 'Undo last save' should be visible, and after clicking Undo,
 * list membership should be restored and any saved rating should remain unchanged.
 */

test.describe('Replacement undo persistence', () => {
  test('preserves undo affordance after leaving and returning to the editor', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Persistence First ${suffix}`
    const removedTitle = `Persistence Removed ${suffix}`
    const manualTitle = `Persistence Manual ${suffix}`
    const first = await createThread(page, {
      title: firstTitle,
      issues_remaining: 1,
      total_issues: 1,
    })
    const removed = await createThread(page, {
      title: removedTitle,
      issues_remaining: 1,
      total_issues: 1,
    })
    const manual = await createThread(page, {
      title: manualTitle,
      issues_remaining: 1,
      total_issues: 1,
    })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const removedIssueId = await getFirstIssueId(page, removed.id)
    const manualIssueId = await getFirstIssueId(page, manual.id)

    await createReadingPlan(page, `Persistence Plan ${suffix}`)
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('New custom CBL name').fill(`Persistence List ${suffix}`)
    await page.getByRole('button', { name: 'Create' }).click()

    for (const series of [firstTitle, removedTitle, manualTitle]) {
      await page.getByLabel('Search issues for custom CBL').fill(series)
      await page.getByRole('button', { name: 'Find issues' }).click()
      await page.getByRole('button', { name: new RegExp(`${series} #1`) }).click()
    }
    await expect(builder.getByRole('list', { name: 'Custom CBL ordered issues' })).toContainText(
      manualTitle,
    )
    await page.getByRole('button', { name: 'Save custom CBL' }).click()
    await expect(builder.getByRole('status')).toContainText('Custom CBL saved.')

    // Get the list ID from the URL after save
    const listUrl = page.url()
    const listIdMatch = listUrl.match(/\/reading-lists\/(\d+)/)
    const listId = listIdMatch ? Number(listIdMatch[1]) : null
    expect(listId).toBeGreaterThan(0)

    // Create CBL source and adoption preview mocks
    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9901,
            name: 'Persistence Source',
            source_path: `persistence-${suffix}.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: 2,
            content_hash: 'persistence-hash',
            revision_sha: 'persistence-revision',
          },
        ]),
      }),
    )
    await page.route('**/api/v1/issue-identity/cbl/9901/adoption-preview', (route) =>
      route.fulfill({
        json: {
          source: {
            source_list_id: 9901,
            source_repository: 'shared/cbls',
            source_path: `persistence-${suffix}.cbl`,
            content_hash: 'persistence-hash',
            revision_sha: 'persistence-revision',
          },
          total_positions: 2,
          entries: [
            {
              cbl_position: 0,
              cbl_entry_id: 1,
              series_name: firstTitle,
              issue_number: '1',
              series_group_id: `first-${suffix}`,
              adoption_class: 'existing',
              adoption_decision: 'included_existing',
              adopted: true,
              resolved_issue_id: firstIssueId,
              resolution_status: 'resolved_exact',
            },
            {
              cbl_position: 1,
              cbl_entry_id: 2,
              series_name: removedTitle,
              issue_number: '1',
              series_group_id: `removed-${suffix}`,
              adoption_class: 'existing',
              adoption_decision: 'included_existing',
              adopted: true,
              resolved_issue_id: removedIssueId,
              resolution_status: 'resolved_exact',
            },
          ],
          summary: {
            reused_existing_count: 2,
            missing_would_create_count: 0,
            excluded_count: 0,
            unresolved_count: 0,
            awaiting_opt_in_count: 0,
            final_adopted_count: 2,
            final_adopted_order: [0, 1],
            reused_existing_positions: [0, 1],
            missing_would_create_positions: [],
            excluded_positions: [],
            unresolved_positions: [],
            awaiting_opt_in_positions: [],
          },
        },
      }),
    )

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Persistence')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Persistence Source/ }).click()

    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toBeVisible()
    await expect(review.getByTestId(`toggle-${removedIssueId}`)).uncheck()
    await review.getByRole('button', { name: 'Confirm replacement of this list' }).click()

    const ordered = builder.getByRole('list', { name: 'Custom CBL ordered issues' })
    await expect(ordered).toContainText(firstTitle)
    await expect(ordered).toContainText(manualTitle)
    await expect(ordered).not.toContainText(removedTitle)

    // === STEP 1: Verify Undo is available after replacement ===
    await expect(builder.getByRole('button', { name: 'Undo last save' })).toBeVisible()

    // === STEP 2: Leave the editor for Reading Lists index and return ===
    // Navigate to the Reading Lists page
    await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })

    // Return to the custom CBL editor
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()

    // === STEP 3: Verify Undo is still available after returning ===
    await expect(builder.getByRole('button', { name: 'Undo last save' })).toBeVisible()

    // === STEP 4: Reload the editor and verify Undo is still available ===
    await page.reload({ waitUntil: 'domcontentloaded' })

    // Re-open the builder after reload
    const reloadedBuilder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await reloadedBuilder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await reloadedBuilder.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))

    // Mock the replacement-snapshots/latest endpoint to return a valid snapshot
    // This simulates the server having a reversible snapshot after the replacement
    await page.route(`**/api/v2/reading-lists/${listId}/replacement-snapshots/latest`, (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        json: {
          snapshot_id: 1,
          expected_updated_at: '2026-01-01T00:00:00Z',
          source_label: 'Persistence Source',
        },
      }),
    )

    // The Undo button should be restored from server state after reload
    await expect(reloadedBuilder.getByRole('button', { name: 'Undo last save' })).toBeVisible()

    // === STEP 5: Click Undo and verify membership is restored and rating is unchanged ===
    // Mock the undo endpoint
    await page.route(`**/api/v2/reading-lists/${listId}/replacements:undo`, async (route) => {
      const request = route.request()
      const body = request.postDataJSON() as { snapshot_id: number; expected_updated_at: string; idempotency_key: string }
      expect(body.snapshot_id).toBe(1)
      expect(body.expected_updated_at).toBe('2026-01-01T00:00:00Z')
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        json: {
          target_list_id: listId,
          snapshot_id: 1,
          updated_at: '2026-01-01T00:01:00Z',
          restored_issue_ids: [firstIssueId, removedIssueId, manualIssueId],
          replayed: false,
        },
      })
    })

    // Also mock the get list endpoint to return the restored state
    await page.route(`**/api/v2/reading-lists/${listId}`, async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        json: {
          id: listId,
          user_id: 1,
          name: `Persistence List ${suffix}`,
          description: '',
          mode: 'strict',
          issue_count: 3,
          entries: [
            { issue_id: firstIssueId, position: 0, gate: 'none', skipped: false, is_checkpoint: false },
            { issue_id: removedIssueId, position: 1, gate: 'none', skipped: false, is_checkpoint: false },
            { issue_id: manualIssueId, position: 2, gate: 'none', skipped: false, is_checkpoint: false },
          ],
          created_at: '2026-01-01T00:00:00Z',
          updated_at: '2026-01-01T00:01:00Z',
          warnings: [],
        },
      })
    })

    await reloadedBuilder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(ordered).toContainText(removedTitle)
    await expect(reloadedBuilder.getByRole('status')).toContainText('Read history and ratings were not changed')

    // Verify the undo affordance is cleared after successful undo
    // Mock the snapshot endpoint to return 404 after undo
    await page.route(`**/api/v2/reading-lists/${listId}/replacement-snapshots/latest`, (route) =>
      route.fulfill({
        status: 404,
        contentType: 'application/json',
        json: { detail: { code: 'replacement_snapshot_not_found', message: 'No reversible replacement snapshot' } },
      }),
    )

    // The Undo button should disappear after successful undo
    await expect(reloadedBuilder.getByRole('button', { name: 'Undo last save' })).not.toBeVisible()
  })
})

// Helper function for catalog page listings
function catalogPage(items: unknown[]) {
  return {
    items,
    total: items.length,
    catalog_total: items.length,
  }
}