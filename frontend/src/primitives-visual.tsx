import React from 'react'
import { createRoot } from 'react-dom/client'
import './index.css'
import MigrationDialog from './components/MigrationDialog'
import PositionMenu from './components/PositionMenu'
import LoadingSpinner from './components/LoadingSpinner'
import Tooltip from './components/Tooltip'
import OverflowMenu from './components/OverflowMenu'
import { DegradedServiceState } from './components/DegradedServiceState'
import { PositionMenuProvider } from './contexts/PositionMenuProvider'
import type { ThreadListItem } from './types'

const thread = {
  id: 1,
  title: 'Saga',
  status: 'active',
  queue_position: 1,
  issues_remaining: 3,
  notes: null,
  total_issues: 5,
  next_unread_issue_id: null,
  next_unread_issue_number: null,
  reading_progress: null,
  blocking_reasons: [],
  is_blocked: false,
  last_activity_at: null,
  created_at: '2024-01-01T00:00:00Z',
} as ThreadListItem

const noop = () => {}

function MenuView() {
  return (
    <PositionMenuProvider>
      <main className="min-h-screen bg-[var(--theme-bg-page)] p-8 text-[var(--theme-text-primary)]">
        <h1 className="mb-6 text-xl font-bold">Series actions</h1>
        <PositionMenu
          thread={thread}
          onMoveToFront={noop}
          onReposition={noop}
          onMoveToBack={noop}
          onEdit={noop}
          onDependencies={noop}
          onDelete={noop}
          onRemoveFromQueue={noop}
          onSnooze={noop}
          snoozeIcon="😴"
          snoozeLabel="Snooze"
        />
      </main>
    </PositionMenuProvider>
  )
}

function TooltipView() {
  return (
    <main className="min-h-screen bg-[var(--theme-bg-page)] p-24 text-[var(--theme-text-primary)]">
      <Tooltip content="Reading progress is updated after you finish an issue.">
        <button type="button" className="action-quiet rounded-lg px-4 py-2">Reading progress</button>
      </Tooltip>
    </main>
  )
}

function OverflowView() {
  return (
    <main className="min-h-screen bg-[var(--theme-bg-page)] p-8 text-[var(--theme-text-primary)]">
      <OverflowMenu
        label="Comic corrections"
        items={[
          { key: 'edit', label: 'Edit metadata', description: 'Correct the selected issue', onSelect: noop },
          { key: 'refresh', label: 'Refresh metadata', onSelect: noop },
        ]}
      />
    </main>
  )
}

const view = new URLSearchParams(window.location.search).get('view') ?? 'migration'
let content: React.ReactNode
if (view === 'menu') {
  content = <MenuView />
} else if (view === 'loading') {
  content = <main className="flex min-h-screen items-center justify-center bg-[var(--theme-bg-page)]"><LoadingSpinner message="Loading reading history" /></main>
} else if (view === 'degraded') {
  content = <main className="min-h-screen bg-[var(--theme-bg-page)]"><DegradedServiceState type="network_error" onRetry={noop} isRetrying /></main>
} else if (view === 'tooltip') {
  content = <TooltipView />
} else if (view === 'overflow') {
  content = <OverflowView />
} else {
  content = <main className="min-h-screen bg-[var(--theme-bg-page)]"><MigrationDialog thread={thread} onComplete={noop} onSkip={noop} onClose={noop} /></main>
}

createRoot(document.getElementById('root')!).render(content)
