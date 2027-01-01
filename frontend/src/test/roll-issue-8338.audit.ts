/**
 * #8338 browser audit: a direct read rating updates the die and the committed
 * projection everywhere, and no direct-read surface promises otherwise.
 *
 * The reader opens the Roll candidate sheet, inspects the in-card rating
 * editor (the retired "does not change the die or My Comics" claim must be
 * gone), then reads the exact issue through the manual workspace. The manual
 * workspace reports the same die prediction a rolled result reports, and the
 * committed direct-rating response advances the header die with no reload and
 * no second roll.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { DICE, openRollPage } from './rollStageFixtures'
import { openRollCandidates } from './rollCandidates'

function viewportFor(projectName: string) {
  return projectName.includes('phone')
    ? { width: 390, height: 844 }
    : { width: 1440, height: 900 }
}

test('direct read surfaces state their real effects and a saved rating steps the die', async ({ page }, info) => {
  const die = { value: 6 }
  await openRollPage(page, viewportFor(info.project.name), die)

  const stageIssue = (issueId: number) => ({
    id: issueId,
    thread_id: 1,
    issue_number: String(issueId - 9),
    status: 'unread',
    position: issueId - 9,
    created_at: '2026-12-01T00:00:00Z',
    read_at: null,
  })

  // The exact-issue lookup behind the direct-read panel resolves both issues
  // of the offered series, so the panel never reports a foreign issue.
  await page.route('**/api/v2/threads/1/issues*', async (route) => {
    if (route.request().method() !== 'GET') return route.fallback()
    return route.fulfill({ json: { issues: [stageIssue(10), stageIssue(11)], next_page_token: null } })
  })
  await page.route(/\/api\/v2\/issues\/10$/, async (route) => {
    if (route.request().method() === 'GET') {
      return route.fulfill({ json: stageIssue(10) })
    }
    if (route.request().method() !== 'PATCH') return route.fallback()
    // The committed direct-rating receipt carries the stepped die, exactly as
    // the server returns it after a direct save steps the ladder (#8338).
    // SAFETY: this stub only answers the app's own rating-save PATCH, whose
    // JSON serializer writes a numeric rating and the literal source 'direct';
    // the handler reads only those two fields.
    const body = route.request().postDataJSON() as { rating?: number; source?: string }
    expect(body.source).toBe('direct')
    die.value = 4
    return route.fulfill({ json: {
      issue: {
        issue_id: 10, issue_number: '1', thread_title: 'Stage Comic 1',
        status: 'read', rating: body.rating ?? 5, read_at: '2026-12-31T00:00:00Z',
      },
      thread: { thread_id: 1, issues_remaining: 1, status: 'active', last_rating: body.rating ?? 5 },
      read_event_created: true,
      rating_event_created: true,
      replayed: false,
      final_rating: body.rating ?? 5,
      die_after: 4,
      die_state: { die: 4, default_die: 6, ladder: [...DICE], last_roll: null },
      pool_version: 2,
      undo_snapshot_id: 908,
    } })
  })

  const dieSize = page.getByTestId('roll-die-size-trigger')
  await expect(dieSize).toHaveText('d6')

  await openRollCandidates(page)
  await page
    .getByTestId('roll-candidates-dialog')
    .getByRole('button', { name: /^Die face 1:/ })
    .click()
  const sheet = page.getByTestId('roll-candidate-actions-modal')
  await expect(sheet).toBeVisible()

  // The in-card rating editor states the real committed effects instead of
  // the retired "direct read only" claim.
  await sheet.getByRole('button', { name: 'Rate / Mark read' }).click()
  const editor = sheet.getByTestId('comic-issue-rating-editor')
  await expect(editor).toContainText('Saving a rating updates your die, reading order and My Comics.')
  await expect(page.getByText(/does not change the die/)).toHaveCount(0)
  await editor.getByRole('button', { name: 'Cancel' }).click()

  // Read the exact issue through the manual workspace.
  await sheet.getByRole('button', { name: 'Read now', exact: true }).click()
  const reader = page.getByTestId('direct-read-issue-panel')
  await expect(reader).toBeVisible()
  const decision = page.getByTestId('rating-region-decision')
  // An empty manual rating promises no die move yet.
  await expect(decision).toContainText('d6 → d6')
  await expect(decision).toContainText('Pick a rating first.')
  await expect(page.getByText(/does not change the die/)).toHaveCount(0)

  // A liked rating shows the same prediction a rolled result shows.
  await page.getByRole('slider').press('End')
  await expect(decision).toContainText('d6 → d4')
  await expect(decision).toContainText('Steps your die like any rating.')
  await expect(decision).toContainText('Keeps your position in My Comics and any pending roll unchanged.')
  await expect(decision).toContainText('Your next die gets smaller.')

  // Save the direct rating: the committed response advances the header die
  // with no reload and no second roll (#8338).
  const saved = page.waitForResponse((response) =>
    response.request().method() === 'PATCH'
    && /\/api\/v2\/issues\/10$/.test(new URL(response.url()).pathname))
  await page.getByRole('button', { name: 'Mark read and save' }).click()
  expect((await saved).ok()).toBeTruthy()
  await expect(dieSize).toHaveText('d4')
})