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
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import {
  browsePage,
  commitCalls,
  commitResult,
  confirmAdd,
  expandVolume,
  openChecklist,
  ownedListRequestIds,
  preview,
  queueCommitResponder,
  renderPage,
  searchFor,
  selectSource,
  serveBrowse,
  serveCommitResponder,
  servePreview,
  source,
} from './CblBrowserPage.fixture'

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
    renderPage()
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
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    const excluded = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' })
    await user.click(excluded)
    await confirmAdd(user)
    await waitFor(() => {
      expect(
        screen.getByText(/ComicPile did not confirm the saved Reading List in time/),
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

  it('mints a new idempotency key when choices change after an unknown outcome (#7110)', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => {
      throw new AxiosError('timeout of 10000ms exceeded', AxiosError.ECONNABORTED)
    })
    queueCommitResponder(() => {
      throw new AxiosError('timeout of 10000ms exceeded', AxiosError.ECONNABORTED)
    })
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    const second = screen.getByRole('checkbox', { name: 'Include Ultimate Spider-Man #2' })
    await user.click(second)
    await confirmAdd(user)
    await waitFor(() => {
      expect(
        screen.getByText(/ComicPile did not confirm the saved Reading List in time/),
      ).toBeInTheDocument()
    })
    expect(commitCalls()).toHaveLength(2)

    // Changing the choice is a new intent: the next submit must not reuse the
    // unknown attempt's key with a different fingerprint.
    await user.click(second)
    queueCommitResponder(() => ({
      data: commitResult({ custom_cbl_list_id: 900, list_version: 1 }),
    }))
    await confirmAdd(user)
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(3)
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/900')
    })
    expect(commitCalls()[2]?.body.idempotency_key).toBeTruthy()
    expect(commitCalls()[2]?.body.idempotency_key).not.toBe(commitCalls()[0]?.body.idempotency_key)
    expect(commitCalls()[2]?.body.entry_decisions).toEqual({ '102': 'include' })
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
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Refresh preview' })).toBeInTheDocument()
    })
    expect(commitCalls()).toHaveLength(2)
    expect(
      screen.queryByText(/ComicPile did not confirm the saved Reading List in time/),
    ).not.toBeInTheDocument()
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
})
