import { screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import {
  commitCalls,
  confirmAdd,
  ownedListRequestIds,
  queueCommitResponder,
  renderPage,
  searchFor,
  selectSource,
} from './CblBrowserPage.fixture'

describe('CblBrowserPage already-adopted refusal (#6634)', () => {
  it('reports the plain error, opens the canonical list and stops without a retry or stale prompt', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({
      status: 409,
      data: {
        detail: {
          code: 'already_adopted',
          message:
            'You already have this source in a Reading List. Open that list to update it.',
          custom_cbl_list_id: 900,
        },
      },
    }))

    renderPage()
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)

    expect(
      await screen.findByText(
        'You already have this source in a Reading List. Open that list to update it.',
      ),
    ).toBeInTheDocument()
    // The refusal names the canonical owned list by stable ID, so the safe
    // next step is opening that list rather than retrying the Add.
    expect(
      screen.getByRole('link', { name: 'Open Reading List #900' }),
    ).toHaveAttribute('href', '/reading-lists/900')
    expect(
      screen.getByRole('button', { name: 'Add this reading order' }),
    ).toBeDisabled()
    // A "you already have it" refusal is not a stale preview: no refresh
    // prompt, no second add, no cache rewrite.
    expect(screen.queryByText(/changed after you reviewed it/)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Refresh preview' })).not.toBeInTheDocument()
    expect(commitCalls()).toHaveLength(1)
    expect(ownedListRequestIds()).toHaveLength(0)
  })

  it('still refuses a repeated add without inventing a list link when no ID is returned', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({
      status: 409,
      data: {
        detail: {
          code: 'already_adopted',
          message: 'You already have this source in a Reading List. Open that list to update it.',
        },
      },
    }))

    renderPage()
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)

    expect(
      await screen.findByText(
        'You already have this source in a Reading List. Open that list to update it.',
      ),
    ).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: /Open Reading List/ })).not.toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Add this reading order' }),
    ).toBeDisabled()
    expect(commitCalls()).toHaveLength(1)
  })
})
