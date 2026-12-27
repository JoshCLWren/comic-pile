import { Bars3Icon, ChevronDownIcon, LockClosedIcon } from '@heroicons/react/24/outline'
import Tooltip from '../../components/Tooltip'
import { MarqueeTitle } from '../../components/MarqueeTitle'
import PositionMenu from '../../components/PositionMenu'
import { ComicIssueCover } from '../../components/ComicIssueCard'
import type { ThreadListItem } from '../../types'
import QueueThreadActions from './QueueThreadActions'

interface QueueThreadRowProps {
  thread: ThreadListItem
  index: number
  isBlocked: boolean
  blockerLabels: string[]
  optimisticPosition?: number
  isMoving: boolean
  positionActionsAvailable: boolean
  sortBy: 'position' | 'alphabetical' | 'created'
  snoozeLabel: string
  snoozeDisabled: boolean
  expanded: boolean
  detailsId: string
  onOpenThread: () => void
  onToggleExpanded: () => void
  onRead: (origin: HTMLElement | null) => void
  onDragStart: React.DragEventHandler<HTMLElement>
  onDragEnd: React.DragEventHandler<HTMLElement>
  onSnooze: () => void
  onMoveToFront: () => void
  onMoveToBack: () => void
  onReposition: () => void
  onEdit: () => void
  onDependencies: () => void
  onRemoveFromQueue?: () => void
}

/**
 * The always-visible, short and wide part of one My Comics row (#7827):
 * cover, title and issue number, position, blocked mark and main action.
 */
export default function QueueThreadRow({
  thread,
  index,
  isBlocked,
  blockerLabels,
  optimisticPosition,
  isMoving,
  positionActionsAvailable,
  sortBy,
  snoozeLabel,
  snoozeDisabled,
  expanded,
  detailsId,
  onOpenThread,
  onToggleExpanded,
  onRead,
  onDragStart,
  onDragEnd,
  onSnooze,
  onMoveToFront,
  onMoveToBack,
  onReposition,
  onEdit,
  onDependencies,
  onRemoveFromQueue,
}: QueueThreadRowProps) {
  return (
    <div className="flex min-w-0 items-center gap-2 p-2 sm:gap-3 sm:px-3 sm:py-1.5">
      <div className="queue-series-art relative shrink-0 self-start sm:self-center">
        <button
          type="button"
          className="block w-full focus-visible:outline-none"
          onClick={onOpenThread}
          // Pointer shortcut: the title button below is the one keyboard stop.
          tabIndex={-1}
          aria-label={`View ${thread.title}`}
        >
          <ComicIssueCover
            coverImageUrl={thread.series_cover_image_url ?? null}
            threadTitle={thread.title}
            issueNumber={thread.next_unread_issue_number ? String(thread.next_unread_issue_number) : ''}
            variant="standard"
            frameClassName="h-12 w-8 rounded-md"
            frameStyle={{ aspectRatio: '2 / 3' }}
            testId="queue-thread-series-cover"
            placeholderTestId="queue-thread-series-cover-placeholder"
          />
        </button>
      </div>
      <div className="flex min-w-0 flex-1 flex-col gap-1 lg:flex-row lg:items-center lg:gap-2">
        <div className="flex min-w-0 flex-1 items-center gap-2">
          <span
            data-testid="queue-thread-position"
            className="shrink-0 rounded-md border border-[var(--theme-border)] bg-[var(--theme-bg-nav)]/90 px-2 py-0.5 text-[11px] font-black tabular-nums text-[var(--theme-text-muted)]"
          >
            #{optimisticPosition ?? thread.queue_position ?? index + 1}
          </span>
          {isMoving && (
            <span
              data-testid="queue-thread-moving"
              role="status"
              className="shrink-0 rounded-md border border-[var(--theme-border)] bg-[var(--theme-bg-nav)]/90 px-2 py-0.5 text-[11px] font-bold text-[var(--theme-text-primary)]"
            >
              Moving…
            </span>
          )}
          <button
            type="button"
            className="min-w-0 flex-1 text-left"
            onClick={onOpenThread}
            aria-label={`Open ${thread.title}`}
            title={thread.title}
            data-queue-thread-title={thread.id}
          >
            <MarqueeTitle title={thread.title} />
          </button>
          {thread.next_unread_issue_number != null && (
            <span className="shrink-0 text-sm font-semibold text-[var(--theme-text-primary)]">
              Next #{thread.next_unread_issue_number}
            </span>
          )}
          {isBlocked && (
            <Tooltip content={blockerLabels[0] ?? 'Waiting for reading requirements'}>
              <LockClosedIcon className="h-4 w-4 shrink-0 text-[var(--theme-continuity-accent)]" role="img" aria-label="Blocked series" />
            </Tooltip>
          )}
          {isBlocked && (
            <span className="shrink-0 rounded-md border border-[var(--theme-continuity-accent)]/40 bg-[var(--theme-bg-nav)]/90 px-2 py-1 text-[10px] font-black uppercase tracking-wider text-[var(--theme-continuity-accent)]">
              Blocked
            </span>
          )}
        </div>
        <div className="flex flex-wrap items-center gap-1 lg:shrink-0 lg:flex-nowrap lg:gap-1.5">
          {positionActionsAvailable && sortBy === 'position' && (
            <Tooltip content="Drag to reorder within My Comics.">
              <button
                type="button"
                className="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg border border-[var(--theme-border)] text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] @2xl:h-9 @2xl:w-9"
                draggable
                onDragStart={onDragStart}
                onDragEnd={onDragEnd}
                aria-label="Drag to reorder"
              >
                <Bars3Icon className="h-5 w-5" aria-hidden="true" />
              </button>
            </Tooltip>
          )}
          <QueueThreadActions
            title={thread.title}
            onRead={onRead}
          />
          <PositionMenu
            thread={thread}
            onMoveToFront={() => onMoveToFront()}
            onReposition={() => onReposition()}
            onMoveToBack={() => onMoveToBack()}
            onEdit={() => onEdit()}
            onDependencies={() => onDependencies()}
            onRemoveFromQueue={onRemoveFromQueue}
            positionActionsAvailable={positionActionsAvailable}
            snoozeLabel={snoozeLabel}
            snoozeDisabled={snoozeDisabled}
            onSnooze={onSnooze}
            sortBy={sortBy}
          />
          <button
            type="button"
            aria-expanded={expanded}
            // The details region is only mounted while expanded, so a collapsed
            // row must not dangle an aria-controls IDREF at it (#8166 review).
            aria-controls={expanded ? detailsId : undefined}
            aria-label={expanded ? `Hide details for ${thread.title}` : `Show details for ${thread.title}`}
            onClick={onToggleExpanded}
            className="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg border border-[var(--theme-border)] text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] @2xl:h-9 @2xl:w-9"
          >
            <ChevronDownIcon
              className={`h-5 w-5 transition-transform ${expanded ? 'rotate-180' : ''}`}
              aria-hidden="true"
            />
          </button>
        </div>
      </div>
    </div>
  )
}
