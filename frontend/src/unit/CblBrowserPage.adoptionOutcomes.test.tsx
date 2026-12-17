import {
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
import {
  commitCalls,
  commitResult,
  confirmAdd,
  expandVolume,
  openChecklist,
  queueCommitResponder,
  renderPage,
  searchFor,
  selectSource,
} from './CblBrowserPage.fixture'

const reader: AuthUser = { id: 42, username: 'reader-42', is_admin: false }

beforeEach(() => {
  reader.id = 42
  sessionStorage.clear()
})

describe('adoption recovery outcome classes (#7110)', () => {
  it('recovers a 502 gateway response by replaying the frozen request', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({ status: 502, data: { detail: 'Bad gateway' } }))
    queueCommitResponder(() => ({
      data: commitResult({ custom_cbl_list_id: 900, list_version: 1 }),
    }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await openChecklist(user)
    await expandVolume(user, 'Ultimate Spider-Man')
    await confirmAdd(user)
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(2)
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/900')
    })
    expect(commitCalls()[1]?.body).toEqual(commitCalls()[0]?.body)
  })

  it('recovers a 408 request timeout by replaying the frozen request', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({ status: 408, data: { detail: 'Request timed out' } }))
    queueCommitResponder(() => ({
      data: commitResult({ custom_cbl_list_id: 900, list_version: 1 }),
    }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(2)
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/900')
    })
    expect(commitCalls()[1]?.body).toEqual(commitCalls()[0]?.body)
  })

  it('answers an already-adopted source truthfully after an ambiguous replay', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({ status: 503, data: { detail: 'Request timed out' } }))
    queueCommitResponder(() => ({
      status: 409,
      data: { detail: { code: 'already_adopted', message: 'You already have this source in a Reading List. Open that list to update it.' } },
    }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)
    await waitFor(() => {
      expect(
        screen.getByText(/You already have this source in a Reading List/),
      ).toBeInTheDocument()
    })
    expect(commitCalls()).toHaveLength(2)
    expect(screen.queryByRole('button', { name: 'Retry original save' })).not.toBeInTheDocument()
  })

  it('shows a definite failure without offering a retry', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({
      status: 500,
      data: { detail: { code: 'adoption_unexpected_error', message: 'Adoption failed unexpectedly. The Reading List was not changed.' } },
    }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)
    await waitFor(() => {
      expect(
        screen.getByText(/Adoption failed unexpectedly/),
      ).toBeInTheDocument()
    })
    expect(commitCalls()).toHaveLength(1)
    expect(screen.queryByRole('button', { name: 'Retry original save' })).not.toBeInTheDocument()
  })

  it('surfaces a validation failure without a retry', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({
      status: 422,
      data: { detail: { code: 'adoption_error', message: 'Some entries need resolution.' } },
    }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)
    await waitFor(() => {
      expect(screen.getByText(/Some entries need resolution/)).toBeInTheDocument()
    })
    expect(commitCalls()).toHaveLength(1)
    expect(screen.queryByRole('button', { name: 'Retry original save' })).not.toBeInTheDocument()
  })

  it('keeps a 401 refusal recoverable', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => ({ status: 401, data: { detail: 'Sign in again' } }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Retry original save' })).toBeInTheDocument()
    })
    expect(commitCalls()).toHaveLength(1)
  })

  it('recovers a connection loss by one frozen replay', async () => {
    const user = userEvent.setup()
    queueCommitResponder(() => {
      throw new AxiosError('Network Error', AxiosError.ERR_NETWORK)
    })
    queueCommitResponder(() => ({
      data: commitResult({ custom_cbl_list_id: 900, list_version: 1 }),
    }))
    renderPage('/cbl-sources', reader)
    await searchFor(user)
    await selectSource(user)
    await confirmAdd(user)
    await waitFor(() => {
      expect(commitCalls()).toHaveLength(2)
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/900')
    })
    expect(commitCalls()[1]?.body).toEqual(commitCalls()[0]?.body)
  })
})