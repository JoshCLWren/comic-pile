import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { readOwnedCblList, saveOwnedCblList } from '../utils/cblAdoptionOwnership'
import {
  commitCalls,
  ownedList,
  ownedListRequestIds,
  renderPage,
  searchFor,
  selectSource,
  serveOwnedListResponder,
} from './CblBrowserPage.fixture'

const old = {
  sourceId: 7, listId: 900, listVersion: 3,
  contentHash: 'hash-1', revisionSha: 'abcdef1234567890',
}

describe('Reopening a source after End (#7240)', () => {
  it('restores Add after a confirmed missing list without submitting anything', async () => {
    const user = userEvent.setup()
    saveOwnedCblList(old)
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await waitFor(() => expect(readOwnedCblList(7)).toBeNull())
    await waitFor(() => expect(screen.getByRole('button', { name: 'Add to my reading lists' })).toBeEnabled())
    expect(ownedListRequestIds()).toEqual([900])
    expect(commitCalls()).toHaveLength(0)
  })

  it('keeps a new adoption that replaced the pointer during the old lookup', async () => {
    const user = userEvent.setup()
    saveOwnedCblList(old)
    const replacement = { ...old, listId: 901 }
    serveOwnedListResponder(id => {
      if (id === 901) return { data: ownedList({ id }) }
      saveOwnedCblList(replacement)
      return { status: 404, data: { detail: 'Reading List not found' } }
    })
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await waitFor(() => expect(ownedListRequestIds()).toContain(901))
    expect(readOwnedCblList(7)).toEqual(replacement)
    expect(commitCalls()).toHaveLength(0)
  })

  it('keeps the pointer on a transient failure', async () => {
    const user = userEvent.setup()
    saveOwnedCblList(old)
    serveOwnedListResponder(() => ({ status: 503, data: { detail: 'Retry later' } }))
    renderPage()
    await searchFor(user)
    await selectSource(user)
    await waitFor(() => expect(ownedListRequestIds()).toContain(900))
    expect(await screen.findByText('Check the linked Reading List before updating it.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Update this Reading List' })).toBeDisabled()
    expect(readOwnedCblList(7)).toEqual(old)
    expect(commitCalls()).toHaveLength(0)
  })
})
