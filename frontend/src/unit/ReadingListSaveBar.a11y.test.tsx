/**
 * Reading List save bar layout and accessibility contract (#6926).
 *
 * jsdom has no layout engine, so the viewport placement is asserted through the
 * bar's responsive classes; the browser spec covers the real geometry. The
 * accessible name, the live status that describes Save, tab order, the
 * measured spacer, the shell-published height that clears content after the
 * editor, and the no-network guarantee are asserted directly.
 */
import { act, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import ReadingListSaveBar from '../components/ReadingListSaveBar'

function renderBar(overrides: Partial<Parameters<typeof ReadingListSaveBar>[0]> = {}) {
  const onSave = vi.fn()
  const onDiscard = vi.fn()
  const view = render(
    <ReadingListSaveBar dirty name="Weekly pulls" saving={false} saveFailed={false} saved={false} onSave={onSave} onDiscard={onDiscard} {...overrides} />,
  )
  return { ...view, onSave, onDiscard }
}

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('ReadingListSaveBar layout and accessibility (#6926)', () => {
  it('names the region and describes Save with the live status line', () => {
    renderBar()
    const region = screen.getByRole('region', { name: 'Reading List save actions' })
    const save = screen.getByRole('button', { name: 'Save changes' })
    expect(region).toContainElement(save)
    expect(save).toHaveAccessibleDescription('Unsaved changes')
    const status = document.getElementById(save.getAttribute('aria-describedby') ?? '')
    expect(status).toHaveAttribute('aria-live', 'polite')
  })

  it('keeps the description in step with the save outcome', () => {
    const { rerender } = renderBar({ saveFailed: true })
    expect(screen.getByRole('button', { name: 'Save changes' })).toHaveAccessibleDescription('Save failed')
    rerender(<ReadingListSaveBar dirty={false} name="Weekly pulls" saving={false} saveFailed={false} saved onSave={vi.fn()} onDiscard={vi.fn()} />)
    expect(screen.getByRole('button', { name: 'Save changes' })).toHaveAccessibleDescription('Changes saved')
  })

  it('reaches Discard before Save with the keyboard', async () => {
    const user = userEvent.setup()
    renderBar()
    await user.tab()
    expect(screen.getByRole('button', { name: 'Discard changes' })).toHaveFocus()
    await user.tab()
    expect(screen.getByRole('button', { name: 'Save changes' })).toHaveFocus()
  })

  it('shows a focus ring on every control and uses theme tokens only', () => {
    renderBar({ error: 'Someone else changed this list.', onRefresh: vi.fn() })
    const region = screen.getByRole('region', { name: 'Reading List save actions' })
    for (const button of screen.getAllByRole('button')) {
      expect(button.className).toContain('focus-visible:ring-2')
      expect(button.className).toContain('focus-visible:ring-[var(--theme-focus-ring)]')
    }
    expect(region.outerHTML).not.toMatch(/#[0-9a-fA-F]{3,8}\b|rgba?\(/)
  })

  it('sits above the mobile nav and safe area, and clears the sidebar from md up', () => {
    renderBar()
    const classes = screen.getByRole('region', { name: 'Reading List save actions' }).className.split(' ')
    expect(classes).toContain('bottom-[calc(var(--mobile-nav-height)+env(safe-area-inset-bottom))]')
    expect(classes).toContain('md:bottom-[max(1rem,env(safe-area-inset-bottom))]')
    // The expanded sidebar is w-72 (18rem): the card never grows past the space beside it.
    expect(classes).toContain('md:w-[min(30rem,calc(100vw-20rem))]')
  })

  it('grows the spacer with the bar so the last entry stays reachable', () => {
    const observers: Array<() => void> = []
    vi.stubGlobal('ResizeObserver', class {
      constructor(callback: () => void) { observers.push(callback) }
      observe() {}
      disconnect() {}
    })
    renderBar()
    const spacer = screen.getByTestId('reading-list-save-bar-spacer')
    expect(spacer.className).toContain('h-28')
    const region = screen.getByRole('region', { name: 'Reading List save actions' })
    Object.defineProperty(region, 'offsetHeight', { configurable: true, value: 164 })
    act(() => observers.forEach((notify) => notify()))
    expect(spacer.style.height).toBe('calc(164px + 1rem)')
  })

  it('publishes its measured height on the shell and removes it on unmount', () => {
    const observers: Array<() => void> = []
    vi.stubGlobal('ResizeObserver', class {
      constructor(callback: () => void) { observers.push(callback) }
      observe() {}
      disconnect() {}
    })
    const shell = document.createElement('div')
    shell.dataset.appShellReady = 'true'
    document.body.appendChild(shell)
    try {
      const { unmount } = renderBar()
      const region = screen.getByRole('region', { name: 'Reading List save actions' })
      Object.defineProperty(region, 'offsetHeight', { configurable: true, value: 96 })
      act(() => observers.forEach((notify) => notify()))
      expect(shell.dataset.savingBarHeight).toBe('true')
      expect(shell.style.getPropertyValue('--reading-list-save-bar-height')).toBe('96px')

      unmount()
      expect(shell.dataset.savingBarHeight).toBeUndefined()
      expect(shell.style.getPropertyValue('--reading-list-save-bar-height')).toBe('')
    } finally {
      shell.remove()
    }
  })

  it('makes no network request while rendering or using the actions', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch')
    const user = userEvent.setup()
    const { onSave, onDiscard } = renderBar()
    await user.click(screen.getByRole('button', { name: 'Discard changes' }))
    await user.click(screen.getByRole('button', { name: 'Save changes' }))
    expect(onDiscard).toHaveBeenCalledTimes(1)
    expect(onSave).toHaveBeenCalledTimes(1)
    expect(fetchSpy).not.toHaveBeenCalled()
  })
})
