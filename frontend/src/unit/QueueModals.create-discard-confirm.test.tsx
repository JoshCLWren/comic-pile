import { useState, type ReactElement } from 'react'
import { fireEvent, render as rtlRender, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastContext'
import { QueueModals } from '../pages/QueuePage/QueueModals'
import { DEFAULT_CREATE_STATE, type QueueFormState } from '../pages/QueuePage/types'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

/**
 * Regression coverage for #5612 (MQA-QUEUE-008): closing a dirty Add Series
 * draft silently discarded it, while the Edit Series draft already asked first.
 */

/**
 * The real slider, dependency builder, migration dialog and issue toggle list
 * stay mounted but closed. The ledger proves the Add Series draft never writes
 * to the server while the reader edits or discards it (the read-only duplicate
 * advisory is the only request it may send).
 */
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

beforeEach(() => {
  ledger = installNetworkLedger(api, {
    // The advisory duplicate lookup is debounced and read-only, so it can
    // land after 350ms of a slow run. Answer it explicitly.
    handlers: { 'POST /api/v2/threads:checkDuplicates': () => ({ data: { matches: [] } }) },
  })
})

afterEach(() => {
  // Editing or discarding a draft may only ever send the read-only duplicate
  // advisory; it must never write.
  expect(
    ledger.requests().filter(
      (request) => request.method !== 'GET' && request.path !== '/api/v2/threads:checkDuplicates',
    ),
  ).toEqual([])
  api.defaults.adapter = originalAdapter
})

function render(ui: ReactElement) {
  return rtlRender(
    <MemoryRouter>
      <ToastProvider>{ui}</ToastProvider>
    </MemoryRouter>,
  )
}

function Harness({ onCloseCreate }: { onCloseCreate: () => void }) {
  const [createForm, setCreateForm] = useState<QueueFormState>(DEFAULT_CREATE_STATE)
  const [editForm, setEditForm] = useState<QueueFormState>(DEFAULT_CREATE_STATE)
  const [isOpen, setIsOpen] = useState(true)

  return (
    <QueueModals
      openModal={isOpen ? 'create' : null}
      createForm={createForm}
      editForm={editForm}
      setCreateForm={setCreateForm}
      setEditForm={setEditForm}
      issuePreview={null}
      issueParseError={null}
      issueParseWarnings={[]}
      issueParseBreakdown={[]}
      editingThread={null}
      repositioningThread={null}
      dependencyThread={null}
      threadToMigrate={null}
      showMigrationDialog={false}
      reactivateThreadId=""
      setReactivateThreadId={vi.fn()}
      issuesToAdd={1}
      setIssuesToAdd={vi.fn()}
      activeThreads={[]}
      completedThreads={[]}
      queueSize={0}
      onCreateSubmit={vi.fn(async (event) => event.preventDefault())}
      onEditSubmit={vi.fn(async (event) => event.preventDefault())}
      onReactivateSubmit={vi.fn(async (event) => event.preventDefault())}
      onRepositionConfirm={vi.fn()}
      onDependencyChanged={vi.fn(async () => undefined)}
      onCloseCreate={() => {
        onCloseCreate()
        setIsOpen(false)
      }}
      onCloseEdit={vi.fn()}
      onCloseReactivate={vi.fn()}
      onCloseReposition={vi.fn()}
      onCloseDependency={vi.fn()}
      onMigrationComplete={vi.fn(async () => undefined)}
      onMigrationSkip={vi.fn()}
      onCloseMigration={vi.fn()}
      onOpenMigrationDialog={vi.fn()}
      isPendingCreate={false}
      isPendingEdit={false}
      isPendingReactivate={false}
      showRollNudge={false}
      onDismissRollNudge={vi.fn()}
      onRollNudgeNavigate={vi.fn()}
    />
  )
}

describe('Add Series discard confirmation (#5612)', () => {
  it('closes an unchanged draft without prompting', async () => {
    const user = userEvent.setup({ delay: null })
    const close = vi.fn()
    render(<Harness onCloseCreate={close} />)

    await user.keyboard('{Escape}')

    expect(close).toHaveBeenCalledTimes(1)
    expect(screen.queryByRole('dialog', { name: 'Discard changes?' })).not.toBeInTheDocument()
  })

  it.each([
    ['Title', 'Watchmen'],
    ['Issues', '1-12'],
    ['Notes', 'borrowed from a friend'],
    ['Issues already read (optional)', '2'],
  ])('asks before discarding a draft with a dirty %s field', async (label, value) => {
    const user = userEvent.setup({ delay: null })
    const close = vi.fn()
    render(<Harness onCloseCreate={close} />)

    fireEvent.change(screen.getByLabelText(label), { target: { value } })
    await user.keyboard('{Escape}')

    expect(close).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog', { name: 'Discard changes?' })).toBeInTheDocument()
  })

  it('asks before discarding a draft whose only edit is an invalid "Issues already read" entry', async () => {
    const user = userEvent.setup({ delay: null })
    const close = vi.fn()
    render(<Harness onCloseCreate={close} />)

    fireEvent.change(screen.getByLabelText('Issues already read (optional)'), { target: { value: '-1' } })
    await user.keyboard('{Escape}')

    expect(close).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog', { name: 'Discard changes?' })).toBeInTheDocument()
  })

  it('asks before discarding a draft whose only edit is a creator credit', async () => {
    const user = userEvent.setup({ delay: null })
    const close = vi.fn()
    render(<Harness onCloseCreate={close} />)

    await user.click(screen.getByRole('button', { name: '+ Add Creator' }))
    await user.keyboard('{Escape}')

    expect(close).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog', { name: 'Discard changes?' })).toBeInTheDocument()
  })

  it('keeps the draft when the reader chooses to keep editing', async () => {
    const user = userEvent.setup({ delay: null })
    const close = vi.fn()
    render(<Harness onCloseCreate={close} />)

    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'Watchmen' } })
    await user.keyboard('{Escape}')
    await user.click(screen.getByRole('button', { name: 'Keep editing' }))

    expect(close).not.toHaveBeenCalled()
    expect(screen.queryByRole('dialog', { name: 'Discard changes?' })).not.toBeInTheDocument()
    expect(screen.getByLabelText('Title')).toHaveValue('Watchmen')
  })

  it('closes the Add Series dialog only after the reader confirms the discard', async () => {
    const user = userEvent.setup({ delay: null })
    const close = vi.fn()
    render(<Harness onCloseCreate={close} />)

    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'Watchmen' } })
    await user.keyboard('{Escape}')
    await user.click(screen.getByRole('button', { name: 'Discard changes' }))

    expect(close).toHaveBeenCalledTimes(1)
    expect(screen.queryByRole('dialog', { name: 'Discard changes?' })).not.toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: 'Add Series' })).not.toBeInTheDocument()
  })
})
