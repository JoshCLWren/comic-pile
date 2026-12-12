import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ComponentProps } from 'react'
import { describe, expect, it, vi } from 'vitest'
import ReadingListSaveBar from '../components/ReadingListSaveBar'

function renderBar(overrides: Partial<ComponentProps<typeof ReadingListSaveBar>> = {}) {
  const props = {
    state: 'clean' as const,
    canSave: false,
    canDiscard: false,
    onSave: vi.fn(),
    onDiscard: vi.fn(),
    ...overrides,
  }
  render(<ReadingListSaveBar {...props} />)
  return props
}

describe('ReadingListSaveBar', () => {
  it('shows a clean draft without implying pending changes', () => {
    renderBar()
    expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent('No unsaved changes')
    expect(screen.getByRole('button', { name: 'Save custom CBL' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Discard changes' })).toBeDisabled()
    expect(screen.getByTestId('reading-list-save-bar')).toHaveAttribute('data-state', 'clean')
  })

  it('immediately exposes unsaved changes and both existing draft actions', async () => {
    const user = userEvent.setup()
    const props = renderBar({ state: 'dirty', canSave: true, canDiscard: true })
    expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent('Unsaved changes')

    const save = screen.getByRole('button', { name: 'Save custom CBL' })
    await user.click(save)
    expect(props.onSave).toHaveBeenCalledTimes(1)
    await user.click(screen.getByRole('button', { name: 'Discard changes' }))
    expect(props.onDiscard).toHaveBeenCalledTimes(1)
  })

  it('distinguishes saving, saved and failure states while blocking duplicate saves', async () => {
    const user = userEvent.setup()
    const onSave = vi.fn()
    const { rerender } = render(
      <ReadingListSaveBar state="saving" canSave={false} canDiscard={false} onSave={onSave} onDiscard={vi.fn()} />,
    )
    expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent('Saving…')
    const saving = screen.getByRole('button', { name: 'Saving…' })
    expect(saving).toBeDisabled()
    await user.click(saving)
    expect(onSave).not.toHaveBeenCalled()

    rerender(<ReadingListSaveBar state="saved" canSave={false} canDiscard={false} onSave={onSave} onDiscard={vi.fn()} />)
    expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent('Saved')

    rerender(
      <ReadingListSaveBar state="failed" canSave canDiscard={false} onSave={onSave} onDiscard={vi.fn()}>
        <p role="alert">Connection lost</p>
      </ReadingListSaveBar>,
    )
    expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent('Save failed')
    expect(screen.getByRole('alert')).toHaveTextContent('Connection lost')
    expect(screen.getByRole('button', { name: 'Save custom CBL' })).toBeEnabled()
  })

  it('keeps the bar keyboard reachable and does not add a second save path', async () => {
    const user = userEvent.setup()
    const props = renderBar({ state: 'dirty', canSave: true, canDiscard: true })
    await user.tab()
    expect(screen.getByRole('button', { name: 'Save custom CBL' })).toHaveFocus()
    await user.keyboard('{Enter}')
    expect(props.onSave).toHaveBeenCalledTimes(1)
    await user.tab()
    expect(screen.getByRole('button', { name: 'Discard changes' })).toHaveFocus()
  })

  it('keeps the confirmation state visible while the existing dialog owns the decision', () => {
    renderBar({ state: 'confirming', canSave: false, canDiscard: false })
    expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent(
      'Confirm the waiting changes to save',
    )
    expect(screen.getByRole('button', { name: 'Save custom CBL' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Discard changes' })).toBeDisabled()
  })
})
