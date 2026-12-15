import { screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import {
  confirmAdd,
  mockApplyCommitted,
  mockCommitSource,
  renderPage,
  searchFor,
  selectSource,
} from './CblBrowserPage.fixture'
import { issueCardsApi } from '../services/issueCardsApi'

vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

describe('CblBrowserPage already-adopted refusal (#6634)', () => {
  it('reports the plain error and stops without a retry or a stale-preview prompt', async () => {
    const user = userEvent.setup()
    const conflict = Object.assign(new Error('Conflict'), {
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'already_adopted',
            message:
              'You already have this source in a Reading List. Open that list to update it.',
          },
        },
      },
    })
    mockCommitSource.mockRejectedValueOnce(conflict)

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
    expect(mockCommitSource).toHaveBeenCalledTimes(1)
    expect(mockApplyCommitted).not.toHaveBeenCalled()
  })
})
