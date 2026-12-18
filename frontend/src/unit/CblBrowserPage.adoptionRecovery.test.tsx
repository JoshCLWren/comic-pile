import {
  act,
  screen,
  waitFor,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { AxiosError } from 'axios'
import {
  beforeEach,
  describe,
  expect,
  it,
} from 'vitest'
import type { AuthUser } from '../types'
import { readOwnedCblList, saveOwnedCblList } from '../utils/cblAdoptionOwnership'
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import {
  browsePage,
  commitCalls,
  commitResult,
  confirmAdd,
  expandVolume,
  openChecklist,
  ownedList,
  ownedListRequestIds,
  preview,
  queueCommitResponder,
  renderPage,
  searchFor,
  selectSource,
  serveBrowse,
  serveCommitResponder,
  serveOwnedList,
  servePreview,
  source,
} from './CblBrowserPage.fixture'

// Real reader identity through the shared fixture's AuthContext.Provider
// seam: mutating `reader.id` mid-test is the account switch under test.
const reader: AuthUser = { id: 42, username: 'reader-42', is_admin: false }

beforeEach(() => {
  reader.id = 42
  sessionStorage.clear()
})

describe('CblBrowserPage adoption recovery (#7110)', () => {
  it('recovers a 503 adoption response by replaying the frozen request (#7110)', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({
      status: 503,
      data: { error: { code: 'database_unavailable', message: 'Database is temporarily unavailable.', status: 'unavailable' } },
    }))
    queueCommitResponder(() => ({
      data: commitResult({ custom_cbl_list_id: 900, list_version: 1 }),
    }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    await user.click(screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' }))
    await confirmAdd(user)
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(2)
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/900')
    })
    // The replay is the frozen submit: same choices, same fingerprint inputs,
    // same key — never a rebuild from mutable page state.
    expect(commitCalls()[1]?.body).toEqual(commitCalls()[0]?.body)
    expect(commitCalls()[0]?.body.entry_decisions).toEqual({ '102': 'exclude' })
    expect(commitCalls()[0]?.body.idempotency_key).toBeTruthy()
    expect(ownedListRequestIds()).toContain(900)
  })

  it('keeps an ambiguous 503 outcome unknown, bounded and choices-preserving (#7110)', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({
      status: 503,
      data: { error: { code: 'database_unavailable', message: 'Database is temporarily unavailable.', status: 'unavailable' } },
    }))
    queueCommitResponder(() => ({
      status: 503,
      data: { error: { code: 'database_unavailable', message: 'Database is temporarily unavailable.', status: 'unavailable' } },
    }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    const excluded = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' })
    await user.click(excluded)
    await confirmAdd(user)
    await waitFor(() => {
      expect(
        screen.getByText(/This save may already have succeeded/),
      ).toBeInTheDocument()
    })
    // Bounded: one attempt plus one frozen replay, never an open retry loop,
    // and never a claim that nothing was saved.
    expect(commitCalls()).toHaveLength(2)
    expect(commitCalls()[1]?.body).toEqual(commitCalls()[0]?.body)
    expect(screen.getByTestId('location')).toHaveTextContent('/cbl-sources')
    expect(screen.getByTestId('location')).not.toHaveTextContent('/reading-lists/900')
    expect(excluded).not.toBeChecked()
  })

  it('replays only the original save after edits and reload (#7110)', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => {
      throw new AxiosError('timeout of 10000ms exceeded', AxiosError.ECONNABORTED)
    })
    queueCommitResponder(() => {
      throw new AxiosError('timeout of 10000ms exceeded', AxiosError.ECONNABORTED)
    })
    const view = renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    const second = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' })
    await user.click(second)
    await confirmAdd(user)
    await waitFor(() => {
      expect(
        screen.getByText(/This save may already have succeeded/),
      ).toBeInTheDocument()
    })
    expect(commitCalls()).toHaveLength(2)

    await user.click(second)
    view.unmount()
    renderPage('/cbl-sources?list=' + source.id, reader)
    const retry = await screen.findByRole('button', { name: 'Retry original save' })
    expect(commitCalls()).toHaveLength(2)
    queueCommitResponder(() => ({
      data: commitResult({ custom_cbl_list_id: 900, list_version: 1 }),
    }))
    await user.click(retry)
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(3)
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/900')
    })
    expect(commitCalls()[2]?.body).toEqual(commitCalls()[0]?.body)
    expect(commitCalls()[2]?.body.entry_decisions).toEqual({ '102': 'exclude' })
  })

  it('preserves the original unknown receipt and newer draft after a refused retry', async () => {
    const user = userEvent.setup()
    const timeout = { status: 503, data: { detail: 'Request timed out' } }
    queueCommitResponder(() => timeout)
    queueCommitResponder(() => timeout)
    queueCommitResponder(() => ({ status: 401, data: { detail: 'Sign in again' } }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    const issue = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' })
    await user.click(issue)
    await confirmAdd(user)
    const retry = { name: 'Retry original save' }
    await screen.findByRole('button', retry)
    await user.click(issue)
    await user.click(screen.getByRole('button', retry))
    await screen.findByRole('button', retry)
    expect(commitCalls()).toHaveLength(3)
    expect(commitCalls()[2]?.body).toEqual(commitCalls()[0]?.body)
    expect(issue).toBeChecked()
    expect(sessionStorage.getItem('comicpile.adoption.v1:42:' + source.id)).not.toBeNull()
  })

  it.each(['retry', 'late success'])('ignores the original reader’s %s after an account switch', async (outcome) => {
    const user = userEvent.setup()
    let settle = (_value: LedgerResponse) => {}
    serveCommitResponder(() => new Promise<LedgerResponse>(resolve => { settle = resolve }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)
    await waitFor(() => expect(commitCalls()).toHaveLength(1))

    reader.id = 43
    await user.click(screen.getByRole('button', { name: 'history-back' }))
    await act(async () => {
      settle(outcome === 'retry'
        ? { status: 503, data: { detail: 'Request timed out' } }
        : { data: commitResult({ custom_cbl_list_id: 900, list_version: 1 }) })
    })
    await waitFor(() => expect(screen.getByLabelText('Search source lists')).not.toBeDisabled())
    expect(commitCalls()).toHaveLength(1)
    expect(ownedListRequestIds()).not.toContain(900)
    expect(screen.getByTestId('location')).toHaveTextContent('/cbl-sources')
    expect(sessionStorage.getItem('comicpile.adoption.v1:42:' + source.id)).not.toBeNull()
    expect(sessionStorage.getItem('comicpile.adoption.v1:43:' + source.id)).toBeNull()
  })

  it('surfaces a stale preview when the frozen replay is refused as stale (#7110)', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({
      status: 503,
      data: { error: { code: 'database_unavailable', message: 'Database is temporarily unavailable.', status: 'unavailable' } },
    }))
    queueCommitResponder(() => ({
      status: 409,
      data: { detail: { code: 'stale_preview', message: 'Source fingerprint mismatch' } },
    }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Refresh preview' })).toBeInTheDocument()
    })
    expect(commitCalls()).toHaveLength(2)
    expect(
      screen.queryByText(/This save may already have succeeded/),
    ).not.toBeInTheDocument()
  })

  it('keeps the current source linked to its own list after another source commits', async () => {
    const user = userEvent.setup()
    let settle = (_value: LedgerResponse) => {}
    serveCommitResponder(() => new Promise<LedgerResponse>(resolve => { settle = resolve }))
    serveBrowse(browsePage({
      items: [source, { ...source, id: 8, name: 'Other Reading Order' }],
      total: 2,
      total_pages: 1,
    }))
    serveOwnedList(ownedList({ id: 901, list_version: 1, user_id: reader.id }))
    saveOwnedCblList({
      sourceId: 8, listId: 901, listVersion: 1,
      contentHash: preview().source.content_hash, revisionSha: preview().source.revision_sha,
    })
    renderPage(['/cbl-sources?list=8', '/cbl-sources?list=7'], reader)
    await waitFor(() => expect(screen.getByRole('button', { name: 'Add to my reading lists' })).toBeEnabled())
    await confirmAdd(user)
    await waitFor(() => expect(commitCalls()).toHaveLength(1))

    await user.click(screen.getByRole('button', { name: 'history-back' }))
    expect(await screen.findByTestId('cbl-owned-list')).toHaveTextContent(
      'Previously added. Linked to your Reading List “My Ultimate List”.',
    )
    await act(async () => {
      settle({ data: commitResult({ custom_cbl_list_id: 900, list_version: 1 }) })
    })
    await waitFor(() => expect(screen.getByLabelText('Search source lists')).not.toBeDisabled())
    expect(screen.getByTestId('location')).toHaveTextContent('/cbl-sources')
    expect(screen.getByTestId('location-search')).toHaveTextContent('?list=8')
    expect(screen.getByTestId('cbl-owned-list')).toHaveTextContent(
      'Previously added. Linked to your Reading List “My Ultimate List”.',
    )
    expect(screen.getByTestId('cbl-owned-list')).not.toHaveTextContent('#901')
    expect(readOwnedCblList(7)?.listId).toBe(900)
    expect(readOwnedCblList(8)?.listId).toBe(901)
    expect(ownedListRequestIds()).not.toContain(900)
    expect(commitCalls()).toHaveLength(1)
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
    renderPage('/cbl-sources', reader)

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
      expect(readOwnedCblList(source.id)?.listId).toBe(900)
      expect(screen.getByLabelText('Search source lists')).not.toBeDisabled()
    })
    expect(ownedListRequestIds()).not.toContain(900)
    expect(screen.getByTestId('location')).toHaveTextContent('/cbl-sources')
    expect(screen.queryByRole('heading', { name: 'Add to my reading lists?' })).not.toBeInTheDocument()
    expect(screen.queryByText(/This save may already have succeeded/)).not.toBeInTheDocument()
  })
})
