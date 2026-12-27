/**
 * Shared dialog, overlay, menu and feedback primitive guard (#6453).
 *
 * Every modal, menu, tooltip and async state in the application routes through
 * these primitives, so a slop treatment here leaks everywhere. This guard
 * asserts the structural contract — no emoji, forced-uppercase titles,
 * monospace labels, gradients, glass-card menus or raw palette colors — and
 * the behavior that must survive the visual cleanup (loading messages,
 * reduced-motion fallbacks, destructive focus visibility).
 */
import '@testing-library/jest-dom/vitest'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import ConfirmDialog from '../components/ConfirmDialog'
import { DegradedServiceState } from '../components/DegradedServiceState'
import LoadingSpinner from '../components/LoadingSpinner'
import Modal from '../components/Modal'
import OverflowMenu from '../components/OverflowMenu'
import Tooltip from '../components/Tooltip'

const COMPONENTS_DIRECTORY = resolve(__dirname, '../components')

const PRIMITIVE_FILES = [
  'Modal.tsx',
  'MigrationDialog.tsx',
  'SimpleMigrationDialog.tsx',
  'ConfirmDialog.tsx',
  'OverlayPortal.tsx',
  'Tooltip.tsx',
  'OverflowMenu.tsx',
  'PositionMenu.tsx',
  'LoadingSpinner.tsx',
  'ImageWithLoading.tsx',
  'LazyDice3D.tsx',
  'AppErrorBoundary.tsx',
  'DegradedServiceState.tsx',
  'TriStateCheckbox.tsx',
] as const

const EMOJI_PATTERN = /[\p{Extended_Pictographic}\p{Emoji_Presentation}]/u

const FORBIDDEN_TREATMENTS: ReadonlyArray<{ label: string; pattern: RegExp }> = [
  { label: 'font-mono', pattern: /font-mono/ },
  { label: 'forced uppercase', pattern: /(?<![\w-])uppercase(?![\w-])/ },
  { label: 'italic accent', pattern: /(?<![\w-])italic(?![\w-])/ },
  { label: 'gradient treatment', pattern: /bg-(?:gradient|linear|radial|conic)-/ },
  { label: 'glass blur', pattern: /backdrop-blur-/ },
  { label: 'legacy palette utility', pattern: /(?:bg|text|border)-(?:white|stone|amber|gray)-\d/ },
]

function readComponent(name: string): string {
  return readFileSync(resolve(COMPONENTS_DIRECTORY, name), 'utf8')
}

describe('shared primitive source guard (#6453)', () => {
  it.each(PRIMITIVE_FILES)('%s carries no slop treatment or emoji', (file) => {
    const source = readComponent(file)
    for (const { label, pattern } of FORBIDDEN_TREATMENTS) {
      const found = source.match(pattern)?.[0] ?? null
      expect(found, `${file} must not use ${label} (found "${found}")`).toBeNull()
    }
    const emoji = source.match(EMOJI_PATTERN)?.[0] ?? null
    expect(
      emoji,
      `${file} must not contain emoji (found ${JSON.stringify(emoji)}); use Heroicons instead`,
    ).toBeNull()
  })

  it('keeps the migration dialog CSS on semantic roles without raw white or uppercase titles', () => {
    const css = readComponent('MigrationDialog.css')
    expect(css).not.toMatch(/text-transform:\s*uppercase/)
    expect(css).not.toMatch(/\bwhite\b/)
    expect(css).not.toMatch(/#[0-9a-f]{3,8}\b|rgba?\(/i)
    expect(css).not.toContain('--accent-primary')
  })

  it('pairs every shared animation with a reduced-motion fallback', () => {
    for (const file of ['LoadingSpinner.tsx', 'DegradedServiceState.tsx', 'LazyDice3D.tsx']) {
      for (const line of readComponent(file).split('\n')) {
        if (!/className/.test(line) || !/animate-(?:spin|pulse|bounce|ping)/.test(line)) continue
        expect(line, `${file} animation needs motion-reduce:animate-none`).toContain(
          'motion-reduce:animate-none',
        )
      }
    }
  })
})

describe('shared primitive behavior (#6453)', () => {
  it('does not force a dialog title to uppercase', () => {
    render(
      <Modal isOpen title="Delete custom list" onClose={vi.fn()}>
        <p>This cannot be undone.</p>
      </Modal>,
    )

    const title = screen.getByRole('heading', { name: 'Delete custom list' })
    expect(title.className).not.toMatch(/uppercase|tracking-widest/)
  })

  it('renders menu surfaces as solid panels rather than glass cards', async () => {
    const user = userEvent.setup()
    render(
      <OverflowMenu
        label="Series actions"
        items={[{ key: 'edit', label: 'Edit', onSelect: vi.fn() }]}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Series actions' }))

    const menu = screen.getByRole('menu', { name: 'Series actions' })
    expect(menu.className).toContain('surface-panel')
    expect(menu.className).not.toMatch(/surface-glass|backdrop-blur/)
  })

  it('keeps tooltip copy readable instead of turning it into a glass card', async () => {
    const user = userEvent.setup()
    render(
      <Tooltip content="Helpful text">
        <button type="button">Hover me</button>
      </Tooltip>,
    )

    await user.hover(screen.getByRole('button', { name: 'Hover me' }))

    const tooltip = screen.getByText('Helpful text')
    expect(tooltip.className).toContain('text-xs')
    expect(tooltip.className).not.toMatch(/surface-glass|backdrop-blur|text-\[10px\]/)
  })

  it('announces the loading message and stops the spinner under reduced motion', () => {
    render(<LoadingSpinner message="Loading plans" />)

    const status = screen.getByRole('status')
    expect(status).toHaveTextContent('Loading plans')
    const spinner = status.querySelector('.animate-spin')
    expect(spinner).not.toBeNull()
    expect(spinner?.className).toContain('motion-reduce:animate-none')
  })

  it('shows degraded state immediately with a reachable retry and reduced-motion spinner', () => {
    render(
      <DegradedServiceState type="network_error" isRetrying onRetry={vi.fn()} />,
    )

    const alert = screen.getByRole('alert')
    expect(alert.className).not.toMatch(/opacity-0/)
    const retry = screen.getByRole('button', { name: 'Retrying...' })
    expect(retry.className).toContain('focus-visible:ring-2')
    expect(retry.className).toContain('focus-visible:ring-[var(--theme-focus-ring)]')
    expect(retry.querySelector('.animate-spin')?.getAttribute('class')).toContain(
      'motion-reduce:animate-none',
    )
  })

  it('keeps the destructive confirmation focus visible', () => {
    render(
      <ConfirmDialog
        isOpen
        title="Delete custom list"
        confirmLabel="Delete"
        isPending={false}
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      >
        <p>This cannot be undone.</p>
      </ConfirmDialog>,
    )

    expect(screen.getByRole('button', { name: 'Delete' }).className).toContain(
      'focus-visible:ring-[var(--theme-focus-ring)]',
    )
  })
})
