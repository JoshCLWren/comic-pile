import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { issueCardsApi } from '../services/issueCardsApi'
import {
  globalAdoptionResult,
  globalDefinition,
  mockGlobalAdopt,
  mockGlobalList,
  mockGlobalRemove,
  renderPage,
} from './CblBrowserPage.fixture'

vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

describe('CblBrowserPage shared definitions', () => {
  it('shows shared definitions with adopted state and adopts/removes per reader', async () => {
    const user = userEvent.setup()
    mockGlobalList
      .mockResolvedValueOnce({
        definitions: [globalDefinition()],
        next_page_token: null,
      })
      .mockResolvedValueOnce({
        definitions: [
          globalDefinition({
            adopter_count: 2,
            my_adoption_id: 55,
            my_custom_cbl_list_id: 900,
            my_resolved_entry_count: 2,
          }),
        ],
        next_page_token: null,
      })
      .mockResolvedValue({
        definitions: [globalDefinition()],
        next_page_token: null,
      })
    mockGlobalAdopt.mockResolvedValue(globalAdoptionResult())
    mockGlobalRemove.mockResolvedValue(undefined)

    renderPage()
    expect(await screen.findByText('Shared CBL definitions')).toBeInTheDocument()
    expect(await screen.findByText('Shared Def')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Adopt' }))
    await waitFor(() => expect(mockGlobalAdopt).toHaveBeenCalledWith(77))
    expect(await screen.findByTestId('global-cbl-adopted-77')).toHaveTextContent('Adopted')
    expect(screen.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/900')
    await user.click(screen.getByRole('button', { name: 'Remove adoption' }))
    await waitFor(() => expect(mockGlobalRemove).toHaveBeenCalledWith(77, 55))
  })
})