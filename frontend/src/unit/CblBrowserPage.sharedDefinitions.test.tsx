import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { cleanup } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { issueCardsApi } from '../services/issueCardsApi'
import {
  globalAdoptionResult,
  globalDefinition,
  mockGlobalAdopt,
  mockGlobalList,
  mockGlobalRemove,
  queryClient,
  renderPage,
} from './CblBrowserPage.fixture'

vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

/** Discovery state for one reader session: `mine` is that reader's own adoption. */
function readerSession(overrides: Parameters<typeof globalDefinition>[0] = {}) {
  return { definitions: [globalDefinition(overrides)], next_page_token: null }
}

describe('CblBrowserPage shared definitions', () => {
  it('shows shared definitions with adopted state and adopts/removes per reader', async () => {
    const user = userEvent.setup()
    mockGlobalList
      .mockResolvedValueOnce(readerSession())
      .mockResolvedValueOnce(
        readerSession({
          adopter_count: 2,
          my_adoption_id: 55,
          my_custom_cbl_list_id: 900,
          my_resolved_entry_count: 2,
        }),
      )
      .mockResolvedValue(readerSession())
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

  it('enrolls two readers independently and leaves the other reader untouched when one adoption is removed', async () => {
    const user = userEvent.setup()
    mockGlobalAdopt
      .mockResolvedValueOnce(globalAdoptionResult({ adoption_id: 55, custom_cbl_list_id: 900 }))
      .mockResolvedValueOnce(globalAdoptionResult({ adoption_id: 66, custom_cbl_list_id: 901 }))
    mockGlobalRemove.mockResolvedValue(undefined)

    // Reader A's session: not adopted yet, then adopted after the click.
    mockGlobalList
      .mockResolvedValueOnce(readerSession())
      .mockResolvedValueOnce(
        readerSession({
          adopter_count: 2,
          my_adoption_id: 55,
          my_custom_cbl_list_id: 900,
          my_resolved_entry_count: 2,
        }),
      )
    renderPage()
    await user.click(await screen.findByRole('button', { name: 'Adopt' }))
    expect(await screen.findByTestId('global-cbl-adopted-77')).toHaveTextContent('Adopted')

    // Reader B's session on the same shared definition: still not adopted by B.
    cleanup()
    queryClient.clear()
    mockGlobalList
      .mockResolvedValueOnce(
        readerSession({ adopter_count: 2, entry_count: 2 }),
      )
      .mockResolvedValue(
        readerSession({
          adopter_count: 3,
          my_adoption_id: 66,
          my_custom_cbl_list_id: 901,
          my_resolved_entry_count: 2,
        }),
      )
    renderPage()
    expect(screen.queryByTestId('global-cbl-adopted-77')).not.toBeInTheDocument()
    expect(await screen.findByTestId('global-cbl-definition-77')).toHaveTextContent('2 adopters')
    await user.click(screen.getByRole('button', { name: 'Adopt' }))
    expect(await screen.findByTestId('global-cbl-adopted-77')).toHaveTextContent('Adopted')
    expect(screen.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/901')

    // Reader A's session again: A removes their own adoption only.
    cleanup()
    queryClient.clear()
    mockGlobalList
      .mockResolvedValueOnce(readerSession({ adopter_count: 2, my_adoption_id: 55, my_custom_cbl_list_id: 900 }))
      .mockResolvedValueOnce(readerSession({ adopter_count: 1 }))
    renderPage()
    await user.click(await screen.findByRole('button', { name: 'Remove adoption' }))
    await waitFor(() => expect(mockGlobalRemove).toHaveBeenCalledWith(77, 55))
    expect(await screen.findByRole('button', { name: 'Adopt' })).toBeInTheDocument()

    // Reader B's session: the definition survives and B's own adoption is intact.
    cleanup()
    queryClient.clear()
    mockGlobalList.mockResolvedValue(
      readerSession({ adopter_count: 1, my_adoption_id: 66, my_custom_cbl_list_id: 901 }),
    )
    renderPage()
    expect(await screen.findByText('Shared Def')).toBeInTheDocument()
    expect(screen.getByTestId('global-cbl-adopted-77')).toHaveTextContent('Adopted')
    expect(screen.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/901')
  })
})