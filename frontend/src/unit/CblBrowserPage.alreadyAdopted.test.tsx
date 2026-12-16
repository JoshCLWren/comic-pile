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
  it('reports the plain error and stops without a retry or a stale-preview prompt', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({
      status: 409,
      data: {
        detail: {
          code: 'already_adopted',
          message:
            'You already have this source in a Reading List. Open that list to update it.',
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
    // A "you already have it" refusal is not a stale preview: no refresh
    // prompt, no second add, no cache rewrite.
    expect(screen.queryByText(/changed after you reviewed it/)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Refresh preview' })).not.toBeInTheDocument()
    expect(commitCalls()).toHaveLength(1)
    expect(ownedListRequestIds()).toHaveLength(0)
  })
})
