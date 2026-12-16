import {
  act,
  screen,
  waitFor,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { AxiosError } from 'axios'
import {
  describe,
  expect,
  it,
} from 'vitest'
import type {
  CBLAdoptionPreview,
  CBLAdoptionPreviewEntry,
  CBLCatalogBrowsePage,
  CBLSourceListDiscoveryItem,
} from '../services/api-cbl-sources'
import {
  MISTER_MIRACLE_OVERLAP,
  SECOND_MISTER_MIRACLE_OVERLAP,
  afterContinuingChoice,
  readingGraphPreview,
  withSavedChoice,
  withoutOverlap,
} from './readingGraphFixture'
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import {
  browsePage,
  commitCalls,
  commitResult,
  confirmAdd,
  entry,
  expandVolume,
  graphCalls,
  lastGraphCall,
  openChecklist,
  ownedList,
  ownedListRequestIds,
  planCallCount,
  preview,
  previewRequestIds,
  queueCommitResponder,
  renderPage,
  searchFor,
  searchPage,
  selectSource,
  serveBrowse,
  serveCommit,
  serveCommitResponder,
  serveGraphPreview,
  serveGraphResponder,
  serveOwnedList,
  serveOwnedListResponder,
  servePreview,
  source,
} from './CblBrowserPage.fixture'
import { saveOwnedCblList } from '../utils/cblAdoptionOwnership'

describe('CblBrowserPage adoption', () => {
  it('selecting a source shows the preview with the consequence summary', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(user)
    expect(previewRequestIds()).toEqual([7])
    await waitFor(() => {
      expect(
        screen.getByText('2 entries · 1 already in ComicPile · 1 will be added'),
      ).toBeInTheDocument()
    })
    expect(screen.queryByText('abcdef12')).not.toBeInTheDocument()
    // Both the source detail header and the adoption preview keep provenance
    // inside collapsed disclosures (#4171).
    expect(screen.getAllByText('Source details')).toHaveLength(2)
  })

  it('uses singular grammar for one entry that needs attention', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(
      user,
      preview({
        entries: [
          entry({
            adoption_class: 'ambiguous_unresolved',
            adoption_decision: 'unresolved',
            adopted: false,
            resolved_issue_id: null,
            canonical_issue_id: null,
            resolution_status: 'ambiguous_no_comicvine_id',
          }),
        ],
        summary: {
          reused_existing_count: 0,
          missing_would_create_count: 0,
          excluded_count: 0,
          unresolved_count: 1,
          awaiting_opt_in_count: 0,
          final_adopted_count: 0,
          final_adopted_order: [],
          reused_existing_positions: [],
          missing_would_create_positions: [],
          excluded_positions: [],
          unresolved_positions: [1],
          awaiting_opt_in_positions: [],
        },
      }),
    )
    expect(screen.getByText(/1 entry · 0 already in ComicPile · 0 will be added · 1 needs attention/)).toBeInTheDocument()
    expect(
      screen.getByText('1 entry still needs attention before this source can be added.'),
    ).toBeInTheDocument()
  })

  it('renders a status label for every adoption decision', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(
      user,
      preview({
        entries: [
          entry({ adoption_decision: 'included_existing', read_status: 'read' }),
          entry({
            cbl_position: 2,
            cbl_entry_id: 102,
            adoption_decision: 'included_existing',
            resolution_status: 'resolved_via_title_number_fallback',
          }),
          entry({
            cbl_position: 3,
            cbl_entry_id: 103,
            adoption_class: 'missing_importable',
            adoption_decision: 'would_create_missing',
            adopted: true,
            resolved_issue_id: null,
            canonical_issue_id: null,
            resolution_status: 'no_owned_issue_for_comicvine_id',
          }),
          entry({
            cbl_position: 4,
            cbl_entry_id: 104,
            adoption_class: 'missing_importable',
            adoption_decision: 'awaiting_opt_in',
            adopted: false,
            resolved_issue_id: null,
            canonical_issue_id: null,
            resolution_status: 'no_owned_issue_for_comicvine_id',
          }),
          entry({
            cbl_position: 5,
            cbl_entry_id: 105,
            adoption_decision: 'excluded',
            adopted: false,
          }),
          entry({
            cbl_position: 6,
            cbl_entry_id: 106,
            adoption_class: 'ambiguous_unresolved',
            adoption_decision: 'unresolved',
            adopted: false,
            resolved_issue_id: null,
            canonical_issue_id: null,
            resolution_status: 'ambiguous_no_comicvine_id',
          }),
        ],
      }),
    )
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    expect(screen.getByText('Already in ComicPile · read')).toBeInTheDocument()
    expect(screen.getByText('Already in ComicPile · matched by title')).toBeInTheDocument()
    expect(screen.getByText('Missing · will be added')).toBeInTheDocument()
    expect(screen.getByText('Missing · choose whether to add')).toBeInTheDocument()
    expect(screen.getByText('Excluded')).toBeInTheDocument()
    expect(screen.getByText('Needs resolution before commit')).toBeInTheDocument()
    expect(
      screen.getByText(
        'This entry has no ComicVine issue ID, so ComicPile cannot match it to an owned comic.',
      ),
    ).toBeInTheDocument()
  })

  it('confirms before adding and opens the owned Reading List by its canonical ID', async () => {
    const user = userEvent.setup()
    const committed = commitResult({
      custom_cbl_list_id: 900,
      list_version: 1,
    })
    serveCommit(committed)
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await user.click(screen.getByRole('button', { name: 'Add this reading order' }))
    expect(commitCalls()).toHaveLength(0)
    expect(screen.getByRole('heading', { name: 'Add this reading order?' })).toBeInTheDocument()
    expect(screen.getByText(/Add Ultimate Universe to a new Reading List you own/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Add reading order' }))
    await waitFor(() => {
      expect(previewRequestIds()).toEqual([7])
      expect(commitCalls()).toEqual([
        {
          id: 7,
          body: {
            entry_decisions: {},
            series_decisions: [],
            series_overrides: [],
            overlap_decisions: [],
            content_hash: 'hash-1',
            revision_sha: 'abcdef1234567890',
            idempotency_key: expect.any(String),
          },
        },
      ])
    })
    await waitFor(() => {
      expect(ownedListRequestIds()).toContain(900)
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/900')
    })
  })

  it('does not offer a legacy Reading Plan target when another list shares the source name', async () => {
    const user = userEvent.setup()
    serveCommit(commitResult({
      custom_cbl_list_id: 901,
      list_version: 1,
    }))
    renderPage()
    await searchFor(user)
    await selectSource(user)

    expect(screen.queryByRole('radio')).not.toBeInTheDocument()
    expect(screen.queryByText(/Choose an existing Reading Plan/)).not.toBeInTheDocument()
    const add = screen.getByRole('button', { name: 'Add this reading order' })
    expect(add).toBeEnabled()
    await user.click(add)
    await user.click(screen.getByRole('button', { name: 'Add reading order' }))
    await waitFor(() => {
      expect(commitCalls()).toEqual([expect.objectContaining({ id: 7 })])
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/901')
    })
  })

  it('reopens the same owned list with saved choices and guards a second update by list version', async () => {
    const user = userEvent.setup()
    saveOwnedCblList({
      sourceId: 7,
      listId: 900,
      listVersion: 3,
      contentHash: 'hash-1',
      revisionSha: 'abcdef1234567890',
    })
    serveBrowse(browsePage({ items: [source], total: 1, total_pages: 1 }))
    serveOwnedList(
      ownedList({
        selections: {
          entry_decisions: {},
          series_decisions: {},
          series_overrides: { '1': 'exclude', '2': 'include' },
        },
      }),
    )
    serveCommit(commitResult({
      custom_cbl_list_id: 900,
      list_version: 4,
    }))
    renderPage('/cbl-sources?list=7')
    await waitFor(() => {
      expect(screen.getByTestId('cbl-owned-list')).toHaveTextContent(
        'Previously added. Linked to Reading List #900',
      )
    })
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Update this Reading List' })).toBeEnabled()
    })

    await user.click(screen.getByRole('button', { name: 'Customize' }))
    await waitFor(() => {
      const checkboxes = screen.getAllByRole('checkbox', { name: /Include .* series/i })
      expect(checkboxes[0]).not.toBeChecked()
    })
    await user.click(screen.getByRole('button', { name: 'Update this Reading List' }))
    expect(screen.getByRole('heading', { name: 'Update this Reading List?' })).toBeInTheDocument()
    expect(screen.getByText(/Reading List #900 · 1 issues/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(commitCalls()).toHaveLength(0)

    await user.click(screen.getByRole('button', { name: 'Update this Reading List' }))
    await user.click(screen.getByRole('button', { name: 'Update Reading List' }))
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(1)
      const body = commitCalls()[0]?.body
      expect(body?.list_version).toBe(3)
      expect(body?.entry_decisions).toEqual({ '101': 'exclude', '102': 'include' })
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/900')
    })
  })

  it('keeps an in-flight commit tracked when Back changes the source view (#4136)', async () => {
    const user = userEvent.setup()
    let resolveCommit: (response: LedgerResponse) => void = () => undefined
    serveCommitResponder(
      () =>
        new Promise<LedgerResponse>((resolve) => {
          resolveCommit = resolve
        }),
    )
    serveBrowse(
      browsePage({ items: [source], total: 1, total_pages: 1 }),
    )
    servePreview(preview())
    renderPage()

    await user.click(await screen.findByRole('button', { name: /Ultimate Universe/ }))
    await confirmAdd(user)
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(1)
    })

    // Pressing browser Back leaves the write running: the pending Add must
    // stay tracked instead of being cleared by the source transition.
    await user.click(screen.getByRole('button', { name: 'history-back' }))
    expect(screen.getByTestId('location')).toHaveTextContent('/cbl-sources')
    expect(await screen.findByRole('heading', { name: 'CBL Sources' })).toBeInTheDocument()
    expect(screen.getByLabelText('Search source lists')).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Search' })).toBeDisabled()
    expect(screen.queryByRole('heading', { name: 'Add this reading order?' })).not.toBeInTheDocument()

    // When the request completes it must not drag the reader away from the
    // view that no longer shows the added source; the cache still learns it.
    await act(async () => {
      resolveCommit({ data: commitResult({ custom_cbl_list_id: 900, list_version: 1 }) })
    })
    await waitFor(() => {
      expect(ownedListRequestIds()).toContain(900)
    })
    expect(screen.getByTestId('location')).toHaveTextContent('/cbl-sources')
    expect(commitCalls()).toHaveLength(1)

    // The settled, out-of-view result is discarded, so the reader can browse.
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Search' })).toBeEnabled()
      expect(screen.getByRole('button', { name: /Ultimate Universe/ })).toBeEnabled()
    })
  })

  it('does not navigate after Back lands during post-commit cache updates (#4136)', async () => {
    const user = userEvent.setup()
    let resolveOwnedListGet: (response: LedgerResponse) => void = () => undefined
    const heldOwnedListGet = new Promise<LedgerResponse>((resolve) => {
      resolveOwnedListGet = resolve
    })
    saveOwnedCblList({
      sourceId: 7,
      listId: 900,
      listVersion: 3,
      contentHash: 'hash-1',
      revisionSha: 'abcdef1234567890',
    })
    serveOwnedList(ownedList())
    serveCommit(commitResult({ custom_cbl_list_id: 900, list_version: 4 }))
    serveBrowse(
      browsePage({ items: [source], total: 1, total_pages: 1 }),
    )
    servePreview(preview())
    renderPage()

    await user.click(await screen.findByRole('button', { name: /Ultimate Universe/ }))
    await waitFor(() => {
      expect(screen.getByTestId('cbl-owned-list')).toHaveTextContent(
        'Previously added. Linked to Reading List #900',
      )
    })
    // Hold the owned-list refetch open so Back can land after the commit settled but
    // before its success callback decides whether to navigate. The real
    // applyCommittedCblAdoption awaits that refetch through invalidateQueries;
    // the saved link makes its query active and settled before the commit.
    serveOwnedListResponder(() => heldOwnedListGet)
    await user.click(screen.getByRole('button', { name: 'Update this Reading List' }))
    await user.click(screen.getByRole('button', { name: 'Update Reading List' }))
    await waitFor(() => {
      expect(ownedListRequestIds()).toHaveLength(2)
    })

    // The request already succeeded, so the Add is no longer pending; the
    // reader can still press Back while the cache write finishes.
    await user.click(screen.getByRole('button', { name: 'history-back' }))
    expect(screen.getByTestId('location')).toHaveTextContent('/cbl-sources')

    await act(async () => {
      resolveOwnedListGet({ data: ownedList() })
    })
    // The completed Add must not drag the reader away from the view Back
    // opened, even though the success callback ran after the navigation.
    expect(screen.getByTestId('location')).toHaveTextContent('/cbl-sources')
  })

  it('cancel on the confirm step creates nothing', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await user.click(screen.getByRole('button', { name: 'Add this reading order' }))
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(commitCalls()).toHaveLength(0)
    expect(screen.queryByRole('heading', { name: 'Add this reading order?' })).not.toBeInTheDocument()
  })

  it('blocks the add when entries need attention', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(
      user,
      preview({
        entries: [
          entry({
            adoption_class: 'ambiguous_unresolved',
            adoption_decision: 'unresolved',
            adopted: false,
            resolved_issue_id: null,
            canonical_issue_id: null,
            resolution_status: 'ambiguous_no_comicvine_id',
          }),
        ],
        summary: {
          reused_existing_count: 0,
          missing_would_create_count: 0,
          excluded_count: 0,
          unresolved_count: 1,
          awaiting_opt_in_count: 0,
          final_adopted_count: 0,
          final_adopted_order: [],
          reused_existing_positions: [],
          missing_would_create_positions: [],
          excluded_positions: [],
          unresolved_positions: [1],
          awaiting_opt_in_positions: [],
        },
      }),
    )
    const addButton = screen.getByRole('button', { name: 'Add this reading order' })
    expect(addButton).toBeDisabled()
    expect(
      screen.getByText(/Some entries need resolution before this source can be added/),
    ).toBeInTheDocument()
    expect(commitCalls()).toHaveLength(0)
  })

  it('customize excludes a volume locally without re-planning (#3482)', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(user)
    expect(planCallCount()).toBe(0)
    await openChecklist(user)
    expect(screen.getByRole('heading', { name: 'Included issues' })).toBeInTheDocument()
    const group = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man series' })
    expect(group).toBeChecked()
    await user.click(group)
    expect(planCallCount()).toBe(0)
    expect(group).not.toBeChecked()
    await waitFor(() => {
      expect(
        screen.getByText('2 entries · 0 already in ComicPile · 0 will be added'),
      ).toBeInTheDocument()
    })
  })

  it('include all and include none set every volume decision locally', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    const group = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man series' })
    await user.click(screen.getByRole('button', { name: 'Include none' }))
    expect(planCallCount()).toBe(0)
    expect(group).not.toBeChecked()
    await user.click(screen.getByRole('button', { name: 'Include all' }))
    expect(group).toBeChecked()
  })

  it('every volume and issue checkbox starts checked on the first add (#4014)', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    expect(screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man series' })).toBeChecked()
    expect(screen.getByText('2 of 2 selected')).toBeInTheDocument()
    await expandVolume(user, 'Ultimate Spider-Man')
    expect(screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #1' })).toBeChecked()
    expect(screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' })).toBeChecked()
  })

  it('unchecking one issue makes its volume checkbox indeterminate (#4014)', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    const group = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man series' })
    const missing = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' })
    await user.click(missing)
    expect(group).toBePartiallyChecked()
    expect(screen.getByText('1 of 2 selected')).toBeInTheDocument()
    await waitFor(() => {
      expect(
        screen.getByText('2 entries · 1 already in ComicPile · 0 will be added'),
      ).toBeInTheDocument()
    })
    // Re-checking that issue restores the volume's checked state.
    await user.click(missing)
    expect(group).toBeChecked()
    expect(screen.getByText('2 of 2 selected')).toBeInTheDocument()
  })

  it('re-checking a volume restores the issues the reader unchecked (#4014)', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    const group = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man series' })
    await user.click(screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' }))
    expect(group).toBePartiallyChecked()
    await user.click(group)
    expect(group).toBeChecked()
    await waitFor(() => {
      expect(
        screen.getByText('2 entries · 1 already in ComicPile · 1 will be added'),
      ).toBeInTheDocument()
    })
  })

  it('keeps two same-named volumes in separate groups (#4014)', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(
      user,
      preview({
        entries: [
          entry({ cbl_position: 1, cbl_entry_id: 101, volume_year: 2012 }),
          entry({
            cbl_position: 2,
            cbl_entry_id: 102,
            series_group_id: 'group-2',
            volume_year: 2019,
          }),
        ],
        summary: {
          reused_existing_count: 2,
          missing_would_create_count: 0,
          excluded_count: 0,
          unresolved_count: 0,
          awaiting_opt_in_count: 0,
          final_adopted_count: 2,
          final_adopted_order: [1, 2],
          reused_existing_positions: [1, 2],
          missing_would_create_positions: [],
          excluded_positions: [],
          unresolved_positions: [],
          awaiting_opt_in_positions: [],
        },
      }),
    )
    await openChecklist(user)
    expect(
      screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man (2012) series' }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man (2019) series' }),
    ).toBeInTheDocument()
  })

  it('per-entry include checkbox uses a unique name and applies locally', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    const owned = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #1' })
    const missing = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' })
    expect(owned).toBeChecked()
    expect(missing).toBeChecked()
    await user.click(missing)
    expect(planCallCount()).toBe(0)
    expect(missing).not.toBeChecked()
    await waitFor(() => {
      expect(
        screen.getByText('2 entries · 1 already in ComicPile · 0 will be added'),
      ).toBeInTheDocument()
    })
  })

  it('unchecking Include on an owned issue excludes it from the committed plan', async () => {
    const user = userEvent.setup()
    serveCommit({
      custom_cbl_list_id: 900,
      list_version: 1,
      reused_positions: [],
      created_positions: [2],
      excluded_positions: [1],
      unresolved_positions: [],
    })
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    const owned = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #1' })
    expect(owned).toBeChecked()
    await user.click(owned)
    expect(owned).not.toBeChecked()
    await waitFor(() => {
      expect(
        screen.getByText('2 entries · 0 already in ComicPile · 1 will be added'),
      ).toBeInTheDocument()
    })
    await confirmAdd(user)
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(1)
    })
    expect(commitCalls()[0]?.body.entry_decisions).toEqual({ '101': 'exclude' })
  })

  it('a 409 on commit surfaces the stale-review message and refresh recovers', async () => {
    const user = userEvent.setup()
    serveCommitResponder(() => ({ status: 409, data: { detail: 'changed' } }))
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)
    await waitFor(() => {
      expect(
        screen.getByText(/This source or its Reading List changed after you reviewed it/),
      ).toBeInTheDocument()
    })
    expect(
      screen.getByRole('button', { name: 'Refresh preview' }),
    ).toBeInTheDocument()
    servePreview(preview())
    await user.click(screen.getByRole('button', { name: 'Refresh preview' }))
    await waitFor(() => {
      expect(previewRequestIds()).toHaveLength(2)
    })
  })

  it('recovers a timed-out commit by replaying its idempotency key, not a second save', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => {
      // The adapter deadline surfaces as axios' ECONNABORTED timeout error.
      throw new AxiosError('timeout of 10000ms exceeded', AxiosError.ECONNABORTED)
    })
    queueCommitResponder(() => ({
      data: commitResult({ custom_cbl_list_id: 900, list_version: 1 }),
    }))
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(2)
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/900')
    })
    const firstKey = commitCalls()[0]?.body.idempotency_key
    expect(firstKey).toBeTruthy()
    expect(commitCalls()[1]?.body.idempotency_key).toBe(firstKey)
    expect(ownedListRequestIds()).toContain(900)
  })

  it('recovers a timed-out commit even after Back changed the source view (#4136)', async () => {
    const user = userEvent.setup()
    let rejectCommit: (error: unknown) => void = () => undefined
    serveCommitResponder(
      () =>
        new Promise<LedgerResponse>((_resolve, reject) => {
          rejectCommit = reject
        }),
    )
    serveBrowse(
      browsePage({ items: [source], total: 1, total_pages: 1 }),
    )
    servePreview(preview())
    renderPage()

    await user.click(await screen.findByRole('button', { name: /Ultimate Universe/ }))
    await confirmAdd(user)
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(1)
    })

    // Pressing browser Back leaves the write running and changes the view away
    // from the added source. The pending Add must stay tracked.
    await user.click(screen.getByRole('button', { name: 'history-back' }))
    expect(screen.getByTestId('location')).toHaveTextContent('/cbl-sources')
    expect(screen.getByLabelText('Search source lists')).toBeDisabled()

    // The server settled the add but its response was lost. The idempotent
    // replay still updates caches, but navigation belongs to the view that
    // made the request: the reader stays on the catalog they returned to.
    queueCommitResponder(() => ({
      data: commitResult({ custom_cbl_list_id: 900, list_version: 1 }),
    }))
    await act(async () => {
      // The adapter deadline surfaces as axios' ECONNABORTED timeout error.
      rejectCommit(new AxiosError('timeout of 10000ms exceeded', AxiosError.ECONNABORTED))
    })
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(2)
      expect(ownedListRequestIds()).toContain(900)
    })
    expect(screen.getByTestId('location')).toHaveTextContent('/cbl-sources')
    expect(screen.queryByRole('heading', { name: 'Add this reading order?' })).not.toBeInTheDocument()
    expect(screen.queryByText(/ComicPile did not confirm the saved Reading List in time/)).not.toBeInTheDocument()
  })

  it('a new search resets the selection and decisions', async () => {
    const user = userEvent.setup()
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await user.click(screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man series' }))
    serveBrowse(searchPage('other'))
    await user.clear(screen.getByLabelText('Search source lists'))
    await user.type(screen.getByLabelText('Search source lists'), 'other')
    await user.click(screen.getByRole('button', { name: 'Search' }))
    await waitFor(() => {
      expect(
        screen.queryByRole('heading', { name: 'Ultimate Universe' }),
      ).not.toBeInTheDocument()
    })
    expect(
      screen.queryByRole('heading', { name: 'Included issues' }),
    ).not.toBeInTheDocument()
  })

  it('skipping an unresolved entry unblocks the add locally', async () => {
    const user = userEvent.setup()
    const unresolvedEntry = entry({
      cbl_position: 2,
      cbl_entry_id: 102,
      issue_number: '2',
      adoption_class: 'ambiguous_unresolved',
      adoption_decision: 'unresolved',
      adopted: false,
      resolved_issue_id: null,
      canonical_issue_id: null,
      resolution_status: 'ambiguous_no_comicvine_id',
    })
    const initialPreview = preview({
      entries: [entry({}), unresolvedEntry],
      summary: {
        reused_existing_count: 1,
        missing_would_create_count: 0,
        excluded_count: 0,
        unresolved_count: 1,
        awaiting_opt_in_count: 0,
        final_adopted_count: 1,
        final_adopted_order: [1],
        reused_existing_positions: [1],
        missing_would_create_positions: [],
        excluded_positions: [],
        unresolved_positions: [2],
        awaiting_opt_in_positions: [],
      },
    })
    renderPage()
    await searchFor(user)
    await selectSource(user, initialPreview)
    expect(
      screen.getByRole('button', { name: 'Add this reading order' }),
    ).toBeDisabled()
    expect(
      screen.getByText(/You can skip individual entries under Customize/),
    ).toBeInTheDocument()
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    await user.click(screen.getByRole('button', { name: 'Skip' }))
    expect(planCallCount()).toBe(0)
    await waitFor(() => {
      expect(screen.getByText('Skipped')).toBeInTheDocument()
      expect(
        screen.getByRole('button', { name: 'Add this reading order' }),
      ).not.toBeDisabled()
    })
    expect(screen.getByText('Need attention').nextElementSibling).toHaveTextContent('0')
    expect(screen.queryByText(/still needs attention/)).not.toBeInTheDocument()
  })

  it('skips a collection entry whose identity needs review instead of offering a false Include choice', async () => {
    const user = userEvent.setup()
    const unresolvedEntry = entry({
      cbl_position: 2,
      cbl_entry_id: 102,
      issue_number: '120',
      series_name: 'X-Men (1963)',
      series_group_id: 'group-x-men',
      adoption_class: 'existing',
      adoption_decision: 'unresolved',
      adopted: false,
      resolved_issue_id: 12,
      canonical_issue_id: 12,
      resolution_status: 'resolved_via_comicvine_canonical',
      is_duplicate_identity: true,
      collection_excluded: true,
      collection_exclusion_reason: 'collection_identity_requires_review',
    })
    const initialPreview = preview({
      entries: [entry({}), unresolvedEntry],
      summary: {
        reused_existing_count: 1,
        missing_would_create_count: 0,
        excluded_count: 0,
        unresolved_count: 1,
        awaiting_opt_in_count: 0,
        final_adopted_count: 1,
        final_adopted_order: [1],
        reused_existing_positions: [1],
        missing_would_create_positions: [],
        excluded_positions: [],
        unresolved_positions: [2],
        awaiting_opt_in_positions: [],
      },
    })
    renderPage()
    await searchFor(user)
    await selectSource(user, initialPreview)
    expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeDisabled()

    await openChecklist(user)
    await expandVolume(user, 'X-Men (1963)')
    expect(screen.queryByRole('checkbox', { name: 'Include X-Men (1963) #120' })).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Skip' }))

    await waitFor(() => {
      expect(screen.getByText('Need attention').nextElementSibling).toHaveTextContent('0')
      expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeEnabled()
    })
    expect(screen.getByRole('button', { name: 'Unskip' })).toBeInTheDocument()
    expect(planCallCount()).toBe(0)

    await user.click(screen.getByRole('button', { name: 'Unskip' }))
    await waitFor(() => {
      expect(screen.getByText('Need attention').nextElementSibling).toHaveTextContent('1')
      expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeDisabled()
    })
  })

  it('keeps unrelated exclusions out of the attention count', async () => {
    const user = userEvent.setup()
    const unresolvedEntry = entry({
      cbl_position: 2,
      cbl_entry_id: 102,
      issue_number: '2',
      adoption_class: 'ambiguous_unresolved',
      adoption_decision: 'unresolved',
      adopted: false,
      resolved_issue_id: null,
      canonical_issue_id: null,
      resolution_status: 'ambiguous_no_comicvine_id',
    })
    const excludedEntry = entry({
      cbl_position: 3,
      cbl_entry_id: 103,
      issue_number: '3',
      series_name: 'Ultimate X-Men',
      series_group_id: 'group-excluded',
      adoption_class: 'existing',
      adoption_decision: 'excluded',
      adopted: false,
      collection_excluded: true,
      collection_exclusion_reason: 'collection_volume_excluded',
    })
    const initialPreview = preview({
      entries: [entry({}), unresolvedEntry, excludedEntry],
      summary: {
        reused_existing_count: 1,
        missing_would_create_count: 0,
        excluded_count: 1,
        unresolved_count: 1,
        awaiting_opt_in_count: 0,
        final_adopted_count: 1,
        final_adopted_order: [1],
        reused_existing_positions: [1],
        missing_would_create_positions: [],
        excluded_positions: [3],
        unresolved_positions: [2],
        awaiting_opt_in_positions: [],
      },
    })
    renderPage()
    await searchFor(user)
    await selectSource(user, initialPreview)

    // A collection exclusion is not an attention entry: only the unresolved
    // entry should count, so the reader sees 1 rather than 0.
    expect(screen.getByText('Need attention').nextElementSibling).toHaveTextContent('1')
    expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeDisabled()

    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    await user.click(screen.getByRole('button', { name: 'Skip' }))

    await waitFor(() => {
      expect(screen.getByText('Need attention').nextElementSibling).toHaveTextContent('0')
      expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeEnabled()
    })
  })

  it('excluding the series of an unresolved entry unblocks the add (#3542)', async () => {
    const user = userEvent.setup()
    const unresolvedEntry = entry({
      cbl_position: 2,
      cbl_entry_id: 102,
      issue_number: '1',
      series_name: 'Ultimate Hawkeye',
      series_group_id: 'group-2',
      adoption_class: 'ambiguous_unresolved',
      adoption_decision: 'unresolved',
      adopted: false,
      resolved_issue_id: null,
      canonical_issue_id: null,
      resolution_status: 'ambiguous_no_comicvine_id',
    })
    const initialPreview = preview({
      entries: [entry({}), unresolvedEntry],
      summary: {
        reused_existing_count: 1,
        missing_would_create_count: 0,
        excluded_count: 0,
        unresolved_count: 1,
        awaiting_opt_in_count: 0,
        final_adopted_count: 1,
        final_adopted_order: [1],
        reused_existing_positions: [1],
        missing_would_create_positions: [],
        excluded_positions: [],
        unresolved_positions: [2],
        awaiting_opt_in_positions: [],
      },
    })
    renderPage()
    await searchFor(user)
    await selectSource(user, initialPreview)
    expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeDisabled()
    expect(
      screen.getByText('1 entry still needs attention before this source can be added.'),
    ).toBeInTheDocument()

    await openChecklist(user)
    const group = screen.getByRole('checkbox', { name: 'Include Ultimate Hawkeye series' })
    expect(group).toBeChecked()
    await user.click(group)
    expect(planCallCount()).toBe(0)
    await expandVolume(user, 'Ultimate Hawkeye')
    await waitFor(() => {
      expect(screen.getByText('Skipped')).toBeInTheDocument()
      expect(
        screen.getByRole('button', { name: 'Add this reading order' }),
      ).not.toBeDisabled()
    })
    expect(screen.queryByText(/still needs attention/)).not.toBeInTheDocument()

    // Skip stays available: the reader can put the entry back to unresolved.
    await user.click(screen.getByRole('button', { name: 'Unskip' }))
    await waitFor(() => {
      expect(
        screen.getByText('Needs resolution before commit'),
      ).toBeInTheDocument()
      expect(screen.getByRole('button', { name: 'Add this reading order' })).toBeDisabled()
    })
  })

  it('skips the reading graph entirely when the source has no real overlap (#4020)', async () => {
    const user = userEvent.setup()
    serveGraphPreview(withoutOverlap())
    renderPage()
    await searchFor(user)
    await selectSource(user)

    await waitFor(() => {
      expect(graphCalls()).toHaveLength(1)
    })
    expect(screen.queryByTestId('reading-graph-summary')).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Add this reading order' }))
    expect(
      screen.getByRole('heading', { name: 'Add this reading order?' }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('heading', { name: 'Resolve overlapping series' }),
    ).not.toBeInTheDocument()
  })

  it('sends only resolved source positions to the reading graph preview (#4014)', async () => {
    const user = userEvent.setup()
    serveGraphPreview(withoutOverlap())
    renderPage()
    await searchFor(user)
    await selectSource(user)

    await waitFor(() => {
      expect(graphCalls()).toHaveLength(1)
    })
    // Position 2 is missing_importable and has no resolved issue yet; the
    // preview API rejects unresolved positions, so only position 1 is sent.
    expect(lastGraphCall()).toEqual({
      id: 7,
      body: expect.objectContaining({ included_positions: [1] }),
    })
  })

  it('asks about a real overlap one series at a time, then shows the new graph (#4020)', async () => {
    const user = userEvent.setup()
    serveGraphResponder((_sourceId, body) => ({
      data: body.overlap_choices.some((choice) => choice.choice === 'continue_series')
        ? afterContinuingChoice()
        : readingGraphPreview(),
    }))
    renderPage()
    await searchFor(user)
    await selectSource(user)

    const summary = await screen.findByTestId('reading-graph-summary')
    expect(summary).toHaveTextContent('Reading graph')
    expect(summary).toHaveTextContent('3 series · 1 rollable · 4 waiting')
    expect(summary).toHaveTextContent('Mister Miracle (1989)')
    expect(summary).toHaveTextContent('Waits for Fourth World #2')
    expect(summary).toHaveTextContent('Needs a decision before saving')

    await user.click(screen.getByRole('button', { name: 'Add this reading order' }))
    expect(
      screen.getByRole('heading', { name: 'Resolve overlapping series' }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('heading', { name: 'Add this reading order?' }),
    ).not.toBeInTheDocument()

    await user.click(
      screen.getByRole('radio', { name: /Mister Miracle waits; JLI continues/ }),
    )
    await waitFor(() => {
      expect(lastGraphCall()).toEqual({
        id: 7,
        body: expect.objectContaining({
          overlap_choices: [
            { overlap_id: MISTER_MIRACLE_OVERLAP.overlap_id, choice: 'continue_series' },
          ],
        }),
      })
    })

    await user.click(screen.getByRole('button', { name: 'Use these choices' }))
    // Finishing the questionnaire continues into the add confirmation.
    expect(
      screen.getByRole('heading', { name: 'Add this reading order?' }),
    ).toBeInTheDocument()
    expect(screen.getByTestId('reading-graph-summary')).toHaveTextContent(
      'Mister Miracle waits; JLI continues',
    )
    expect(screen.getByTestId('reading-graph-summary')).toHaveTextContent(
      '3 series · 2 rollable · 3 waiting',
    )

    serveCommit(commitResult({ custom_cbl_list_id: 900, list_version: 1 }))
        await user.click(screen.getByRole('button', { name: 'Add reading order' }))
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(1)
    })
    expect(commitCalls()[0]?.body.overlap_decisions).toEqual([
      { overlap_id: MISTER_MIRACLE_OVERLAP.overlap_id, choice: 'continue_series' },
    ])
  })

  it('restores a saved series decision without asking again (#4020)', async () => {
    const user = userEvent.setup()
    serveGraphPreview(withSavedChoice('continue_series'))
    renderPage()
    await searchFor(user)
    await selectSource(user)

    const summary = await screen.findByTestId('reading-graph-summary')
    await waitFor(() => {
      expect(summary).toHaveTextContent('Mister Miracle waits; JLI continues')
    })
    expect(summary).not.toHaveTextContent('Needs a decision before saving')
    expect(
      screen.getByRole('button', { name: 'Review series decisions' }),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Add this reading order' }))
    expect(
      screen.getByRole('heading', { name: 'Add this reading order?' }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('heading', { name: 'Resolve overlapping series' }),
    ).not.toBeInTheDocument()

    serveCommit(commitResult({ custom_cbl_list_id: 900, list_version: 1 }))
        await user.click(screen.getByRole('button', { name: 'Add reading order' }))
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(1)
    })
    expect(commitCalls()[0]?.body.overlap_decisions).toEqual([
      { overlap_id: MISTER_MIRACLE_OVERLAP.overlap_id, choice: 'continue_series' },
    ])
  })

  it('asks about same-named volumes separately (#4020)', async () => {
    const user = userEvent.setup()
    serveGraphPreview(
      readingGraphPreview({
        overlaps: [MISTER_MIRACLE_OVERLAP, SECOND_MISTER_MIRACLE_OVERLAP],
      }),
    )
    renderPage()
    await searchFor(user)
    await selectSource(user)

    await screen.findByTestId('reading-graph-summary')
    await user.click(screen.getByRole('button', { name: 'Resolve 2 series overlaps' }))
    expect(screen.getByText('Overlap 1 of 2')).toBeInTheDocument()
    expect(
      screen.getByRole('heading', {
        name: 'Should Justice League International (1987) continue while Mister Miracle (1989) waits?',
      }),
    ).toBeInTheDocument()

    await user.click(
      screen.getByRole('radio', { name: /Mister Miracle waits; JLI continues/ }),
    )
    serveGraphPreview(
      readingGraphPreview({
        overlaps: [
          { ...MISTER_MIRACLE_OVERLAP, selected_choice: 'continue_series' },
          SECOND_MISTER_MIRACLE_OVERLAP,
        ],
      }),
    )
    await user.click(screen.getByRole('button', { name: 'Next series' }))
    expect(screen.getByText('Overlap 2 of 2')).toBeInTheDocument()
    expect(
      screen.getByRole('heading', {
        name: 'Should Justice League International (1987) continue while Mister Miracle (2019) waits?',
      }),
    ).toBeInTheDocument()
  })

  it('keeps the one-decision flow when the reading graph is unavailable (#4020)', async () => {
    const user = userEvent.setup()
    const committed = commitResult({ custom_cbl_list_id: 900, list_version: 1 })
    serveCommit(committed)
        serveGraphResponder(() => ({ status: 404, data: { detail: 'Not Found' } }))
    renderPage()
    await searchFor(user)
    await selectSource(user)

    await waitFor(() => {
      expect(
        screen.getByText(/ComicPile could not load the reading graph/),
      ).toBeInTheDocument()
    })
    const addButton = screen.getByRole('button', { name: 'Add this reading order' })
    expect(addButton).not.toBeDisabled()
    await user.click(addButton)
    expect(
      screen.getByRole('heading', { name: 'Add this reading order?' }),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Add reading order' }))
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(1)
    })
    await waitFor(() => {
      expect(ownedListRequestIds()).toContain(900)
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/900')
    })
  })

  it('blocks adding when the proposed graph contains a cycle (#4020)', async () => {
    const user = userEvent.setup()
    serveGraphPreview(
      readingGraphPreview({
        cycle_errors: [
          {
            code: 'series_overlap_cycle',
            message: 'Fourth World #2 and Mister Miracle #1 would wait on each other.',
          },
        ],
      }),
    )
    renderPage()
    await searchFor(user)
    await selectSource(user)

    await waitFor(() => {
      expect(
        screen.getByRole('button', { name: 'Add this reading order' }),
      ).toBeDisabled()
    })
    expect(
      screen.getByText('Fourth World #2 and Mister Miracle #1 would wait on each other.'),
    ).toBeInTheDocument()
    expect(
      screen.getByText('Resolve the reading-order loop before adding this source.'),
    ).toBeInTheDocument()
  })

  it('shows the graph, the loop, and a resolve path when a cycle has no overlap questions (#5379)', async () => {
    const user = userEvent.setup()
    const cyclePreview = readingGraphPreview({
      overlaps: [],
      cycle_errors: [
        {
          code: 'reading_constraint_cycle',
          message:
            'Reading constraint cycle: Supreme #1 --source order--> Alpha Flight #1 --source order--> Supreme #1.',
        },
      ],
    })
    // The loop exists only while both series are included; excluding one
    // breaks it, so the server answers without a cycle for the rest.
    serveGraphResponder((_sourceId, body) => ({
      data: body.included_positions.includes(1) ? cyclePreview : withoutOverlap(),
    }))
    renderPage()
    await searchFor(user)
    await selectSource(
      user,
      preview({
        entries: [
          entry({
            cbl_entry_id: 101,
            cbl_position: 1,
            series_name: 'Supreme',
            issue_number: '1',
            series_group_id: 'group-supreme',
            resolved_issue_id: 11,
          }),
          entry({
            cbl_entry_id: 102,
            cbl_position: 2,
            series_name: 'Alpha Flight',
            issue_number: '1',
            series_group_id: 'group-alpha-flight',
            resolved_issue_id: 12,
          }),
        ],
        summary: {
          reused_existing_count: 2,
          missing_would_create_count: 0,
          final_adopted_count: 2,
          final_adopted_order: [1, 2],
          reused_existing_positions: [1, 2],
          missing_would_create_positions: [],
        },
      }),
    )

    await waitFor(() => {
      expect(
        screen.getByRole('button', { name: 'Add this reading order' }),
      ).toBeDisabled()
    })
    // The loop itself must be visible, not just the disabled-button tooltip.
    expect(screen.getByTestId('reading-graph-summary')).toBeInTheDocument()
    expect(
      screen.getByText(/Reading constraint cycle: Supreme #1/),
    ).toBeInTheDocument()
    expect(
      screen.getByText('Resolve the reading-order loop before adding this source.'),
    ).toBeInTheDocument()
    // A resolve path must be visible: the reader can break the loop from the checklist.
    expect(
      screen.getByText(/exclude one of the series in this loop under Customize/i),
    ).toBeInTheDocument()

    // Recovery: excluding a loop series re-checks the graph and enables Add.
    await openChecklist(user)
    await expandVolume(user, 'Supreme')
    await user.click(screen.getByRole('checkbox', { name: 'Include Supreme #1' }))
    await waitFor(() => {
      expect(lastGraphCall()).toEqual({
        id: 7,
        body: expect.objectContaining({ included_positions: [2] }),
      })
    })
    await waitFor(() => {
      expect(screen.queryByText(/Reading constraint cycle/)).not.toBeInTheDocument()
    })
    await waitFor(() => {
      expect(
        screen.getByRole('button', { name: 'Add this reading order' }),
      ).toBeEnabled()
    })
  })

  it('keeps each source\'s own checklist choices when switching sources (#4014)', async () => {
    const user = userEvent.setup()
    renderPage()

    const sourceA: CBLSourceListDiscoveryItem = {
      id: 7,
      name: 'Source A',
      source_path: 'A.cbl',
      source_repository: 'JoshCLWren/CBL-ReadingLists',
      declared_issue_count: 2,
      content_hash: 'hash-a',
      revision_sha: 'aaaa',
    }
    const sourceB: CBLSourceListDiscoveryItem = {
      id: 8,
      name: 'Source B',
      source_path: 'B.cbl',
      source_repository: 'JoshCLWren/CBL-ReadingLists',
      declared_issue_count: 2,
      content_hash: 'hash-b',
      revision_sha: 'bbbb',
    }

    serveBrowse(searchPage('x', [sourceA, sourceB]))
    await user.type(screen.getByLabelText('Search source lists'), 'x')
    await user.click(screen.getByRole('button', { name: 'Search' }))
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /Source A/ })).toBeInTheDocument()
      expect(screen.getByRole('button', { name: /Source B/ })).toBeInTheDocument()
    })

    const previewA = preview({ source: { source_list_id: 7, content_hash: 'hash-a' } })
    const previewB = preview({
      source: { source_list_id: 8, content_hash: 'hash-b' },
      entries: [
        entry({
          cbl_entry_id: 201,
          series_name: 'Series B',
          issue_number: '1',
          series_group_id: 'group-b',
        }),
        entry({
          cbl_position: 2,
          cbl_entry_id: 202,
          series_name: 'Series B',
          issue_number: '2',
          series_group_id: 'group-b',
          adoption_class: 'missing_importable',
          adoption_decision: 'would_create_missing',
          adopted: true,
          resolved_issue_id: null,
          canonical_issue_id: null,
          resolution_status: 'no_owned_issue_for_comicvine_id',
        }),
      ],
    })

    // Source A: exclude issue #2.
    servePreview(previewA)
    await user.click(screen.getByRole('button', { name: /Source A/ }))
    await waitFor(() => {
      expect(screen.getByRole('heading', { name: 'Source A' })).toBeInTheDocument()
    })
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    await user.click(screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' }))
    expect(screen.getByText('2 entries · 1 already in ComicPile · 0 will be added')).toBeInTheDocument()

    // Source B: fresh choices, everything included. The preview owns the page,
    // so the reader returns to the results list before opening another source.
    servePreview(previewB)
    await user.click(screen.getByRole('link', { name: 'Back to results' }))
    await user.click(await screen.findByRole('button', { name: /Source B/ }))
    await waitFor(() => {
      expect(screen.getByRole('heading', { name: 'Source B' })).toBeInTheDocument()
    })
    await openChecklist(user)
    expect(screen.getByRole('checkbox', { name: 'Include Series B series' })).toBeChecked()

    // Return to Source A: its issue choice is restored.
    servePreview(previewA)
    await user.click(screen.getByRole('link', { name: 'Back to results' }))
    await user.click(await screen.findByRole('button', { name: /Source A/ }))
    await waitFor(() => {
      expect(screen.getByRole('heading', { name: 'Source A' })).toBeInTheDocument()
    })
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    expect(
      screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' }),
    ).not.toBeChecked()

    // The commit uses Source A's restored choice.
    serveCommit(commitResult({ custom_cbl_list_id: 900, list_version: 1 }))
        await confirmAdd(user)
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(1)
    })
    expect(commitCalls()[0]?.body.entry_decisions).toEqual({ '102': 'exclude' })
  })
})
