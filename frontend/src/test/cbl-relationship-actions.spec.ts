/**
 * #6947 browser acceptance: the adoption preview consumes the existing
 * Reading List relationship response without a second matching service or
 * write path. An exact ordered match opens its stable participation instead
 * of offering a new-list Add, a partial adaptation shows ordered evidence and
 * stays review-only, and discovery, opening and cancellation never write.
 */
import { expect, test } from './fixtures'
import {
  LIST_ID,
  REVISION_SHA,
  SOURCE_ID,
  installCblRoutes,
  type CommitPayload,
} from './cbl-add-update-owned-list.fixtures'

const exactRelationship = {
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
}

const partialAdaptation = {
  definition_id: 701,
  reading_list_id: 901,
  reading_list_name: 'Absolute Universe',
  relationship: 'adaptation',
  occurrence_status: 'partial',
  list_occurrence_count: 105,
  source_occurrence_count: 100,
  ordered_common_occurrence_count: 76,
  list_only_occurrence_count: 29,
  source_only_occurrence_count: 24,
  repeated_list_occurrence_count: 0,
  repeated_source_occurrence_count: 0,
  list_unresolved_occurrence_count: 0,
  source_unresolved_occurrence_count: 0,
  explicitly_linked: true,
  source_link_status: 'linked_current_revision',
}

test.describe('CBL source relationship actions', () => {
  test('an exact followed match opens by stable ID and never writes', async ({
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
      relationships: [exactRelationship],
    })

    await page.goto('/cbl-sources?list=42')
    await expect(
      page.getByTestId('cbl-source-detail').getByRole('heading', { name: 'Ultimate Universe' }),
    ).toBeVisible()

    // Discovery is read-only and the exact match replaces the default Add.
    const open = page.getByRole('link', { name: 'Open existing Reading List' })
    await expect(open).toBeVisible()
    await expect(open).toHaveAttribute('href', `/reading-lists/${LIST_ID}`)
    await expect(page.getByRole('button', { name: 'Add to my reading lists' })).toHaveCount(0)
    expect(commits).toHaveLength(0)

    // Opening the existing participation is a read, not an adoption write.
    await open.click()
    await expect(page).toHaveURL(new RegExp(`/reading-lists/${LIST_ID}$`))
    await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
    expect(commits).toHaveLength(0)
  })

  test('a partial adaptation shows ordered evidence and cancel never writes', async ({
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
      source_occurrence_count: 100,
      relationships: [partialAdaptation],
    })

    await page.goto('/cbl-sources?list=42')
    await expect(
      page.getByTestId('cbl-source-detail').getByRole('heading', { name: 'Ultimate Universe' }),
    ).toBeVisible()

    // The existing list is named with its stable ID and ordered evidence.
    const notice = page.getByTestId('cbl-adoption-relationships')
    await expect(notice).toContainText('Absolute Universe')
    await expect(notice).toContainText('Adaptation · partial overlap')
    await expect(notice).toContainText('76 shared in order')
    await expect(notice).toContainText('29 list-only')
    await expect(notice).toContainText('24 source-only')
    await expect(notice).toContainText('Nothing is linked or replaced automatically')
    await expect(notice).not.toContainText('#901')
    await expect(page.getByRole('link', { name: 'Review “Absolute Universe”' })).toHaveAttribute(
      'href',
      '/reading-lists/901',
    )
    // A partial adaptation is not exact: the explicit Add remains and never
    // auto-links the existing list.
    await expect(page.getByRole('link', { name: 'Open existing Reading List' })).toHaveCount(0)

    // A local customization survives the relationship evidence and cancel.
    await page.getByRole('button', { name: 'Customize' }).click()
    await page.getByRole('button', { name: 'Show issues for Ultimate Spider-Man' }).click()
    const firstIssue = page.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #1' })
    await firstIssue.uncheck()

    // Cancellation leaves the list, history and saved choices untouched.
    await page.getByRole('button', { name: 'Add to my reading lists' }).click()
    await expect(page.getByRole('heading', { name: 'Add to my reading lists?' })).toBeVisible()
    await page.getByRole('button', { name: 'Cancel' }).click()
    await expect(page.getByText('Already in ComicPile · read')).toBeVisible()
    await expect(firstIssue).not.toBeChecked()
    expect(commits).toHaveLength(0)
  })
})
