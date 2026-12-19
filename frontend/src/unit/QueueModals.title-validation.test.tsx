import { useState, type ReactElement } from 'react'
import { render as rtlRender, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueueModals } from '../pages/QueuePage/QueueModals'
import { DEFAULT_CREATE_STATE, type QueueFormState } from '../pages/QueuePage/types'
import { ToastProvider } from '../contexts/ToastContext'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

beforeEach(() => {
  transport = installReadingListTransport({
    'POST /api/v2/threads:checkDuplicates': () => ({ data: { matches: [] } }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

function render(ui: ReactElement) {
  return rtlRender(
    <MemoryRouter>
      <ToastProvider>{ui}</ToastProvider>
    </MemoryRouter>,
  )
}

const ERROR_TEXT = 'Title cannot be empty or whitespace only'

function CreateHarness() {
  const [createForm, setCreateForm] = useState<QueueFormState>(DEFAULT_CREATE_STATE)
  const [editForm, setEditForm] = useState<QueueFormState>(DEFAULT_CREATE_STATE)
  return (
    <QueueModals
      openModal="create"
      createForm={createForm}
      editForm={editForm}
      setCreateForm={setCreateForm}
      setEditForm={setEditForm}
      issuePreview={1}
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
      onCloseCreate={vi.fn()}
      onCloseEdit={vi.fn()}
      onCloseReactivate={vi.fn()}
      onCloseReposition={vi.fn()}
      onCloseDependency={vi.fn()}
      onMigrationComplete={vi.fn(async () => undefined)}
      onMigrationSkip={vi.fn()}
      onCloseMigration={vi.fn()}
      onOpenMigrationDialog={vi.fn()}
      onCloseAddSeriesComicVine={vi.fn()}
      isPendingCreate={false}
      isPendingEdit={false}
      isPendingReactivate={false}
      showRollNudge={false}
      onDismissRollNudge={vi.fn()}
      onRollNudgeNavigate={vi.fn()}
    />
  )
}

function EditHarness() {
  const [createForm, setCreateForm] = useState<QueueFormState>(DEFAULT_CREATE_STATE)
  const [editForm, setEditForm] = useState<QueueFormState>(DEFAULT_CREATE_STATE)
  return (
    <QueueModals
      openModal="edit"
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
      onCloseCreate={vi.fn()}
      onCloseEdit={vi.fn()}
      onCloseReactivate={vi.fn()}
      onCloseReposition={vi.fn()}
      onCloseDependency={vi.fn()}
      onMigrationComplete={vi.fn(async () => undefined)}
      onMigrationSkip={vi.fn()}
      onCloseMigration={vi.fn()}
      onOpenMigrationDialog={vi.fn()}
      onCloseAddSeriesComicVine={vi.fn()}
      isPendingCreate={false}
      isPendingEdit={false}
      isPendingReactivate={false}
      showRollNudge={false}
      onDismissRollNudge={vi.fn()}
      onRollNudgeNavigate={vi.fn()}
    />
  )
}

describe('QueueModals title validation (create dialog)', () => {
  it('blocks empty titles, shows the linked error, and disables submit', () => {
    render(<CreateHarness />)
    // SAFETY: getByLabelText returns HTMLElement; test reads input.value and types into it
    const input = screen.getByLabelText('Title') as HTMLInputElement
    const submit = screen.getByRole('button', { name: 'Create Series' })
    expect(input).toHaveAttribute('aria-invalid', 'true')
    expect(screen.getByText(ERROR_TEXT)).toBeInTheDocument()
    expect(submit).toBeDisabled()
  })

  it('recovers after a valid title is entered', async () => {
    const user = userEvent.setup()
    render(<CreateHarness />)
    // SAFETY: getByLabelText returns HTMLElement; test reads input.value and types into it
    const input = screen.getByLabelText('Title') as HTMLInputElement
    const submit = screen.getByRole('button', { name: 'Create Series' })
    await user.type(input, 'Valid Title')
    expect(input).toHaveAttribute('aria-invalid', 'false')
    expect(screen.queryByText(ERROR_TEXT)).not.toBeInTheDocument()
    expect(submit).not.toBeDisabled()
  })

  it('blocks whitespace-only input typed into the field', async () => {
    const user = userEvent.setup()
    render(<CreateHarness />)
    // SAFETY: getByLabelText returns HTMLElement; test reads input.value and types into it
    const input = screen.getByLabelText('Title') as HTMLInputElement
    const submit = screen.getByRole('button', { name: 'Create Series' })
    await user.type(input, '   ')
    expect(input).toHaveAttribute('aria-invalid', 'true')
    expect(screen.getByText(ERROR_TEXT)).toBeInTheDocument()
    expect(submit).toBeDisabled()
  })
})

describe('QueueModals title validation (edit dialog)', () => {
  it('blocks empty titles, shows the linked error, and disables submit', () => {
    render(<EditHarness />)
    // SAFETY: getByLabelText returns HTMLElement; test reads input.value and types into it
    const input = screen.getByLabelText('Title') as HTMLInputElement
    const submit = screen.getByRole('button', { name: 'Save Changes' })
    expect(input).toHaveAttribute('aria-invalid', 'true')
    expect(screen.getByText(ERROR_TEXT)).toBeInTheDocument()
    expect(submit).toBeDisabled()
  })

  it('recovers after a valid title is entered', async () => {
    const user = userEvent.setup()
    render(<EditHarness />)
    // SAFETY: getByLabelText returns HTMLElement; test reads input.value and types into it
    const input = screen.getByLabelText('Title') as HTMLInputElement
    const submit = screen.getByRole('button', { name: 'Save Changes' })
    await user.type(input, 'Valid Title')
    expect(input).toHaveAttribute('aria-invalid', 'false')
    expect(screen.queryByText(ERROR_TEXT)).not.toBeInTheDocument()
    expect(submit).not.toBeDisabled()
  })

  it('blocks whitespace-only input typed into the field', async () => {
    const user = userEvent.setup()
    render(<EditHarness />)
    // SAFETY: getByLabelText returns HTMLElement; test reads input.value and types into it
    const input = screen.getByLabelText('Title') as HTMLInputElement
    const submit = screen.getByRole('button', { name: 'Save Changes' })
    await user.type(input, '   ')
    expect(input).toHaveAttribute('aria-invalid', 'true')
    expect(screen.getByText(ERROR_TEXT)).toBeInTheDocument()
    expect(submit).toBeDisabled()
  })
})
