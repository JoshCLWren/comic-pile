import { EligibilityExplanation } from '../../components/EligibilityExplanation'
import { Bars3Icon, LockClosedIcon } from '@heroicons/react/24/outline'
import { ReadingBoundaryExplanation } from '../../components/ReadingBoundaryExplanation'
import { RecoveryActionLinks } from '../../components/RecoveryActionLinks'
import type { RecoveryLink } from '../../utils/recoveryActions'
import type { ReadingBoundaryExplanation as BoundaryExplanation } from '../../services/api-reading-boundaries'
import { Link } from 'react-router-dom'
import { Fragment, useRef, useState } from 'react'
import Tooltip from '../../components/Tooltip'
import { MarqueeTitle } from '../../components/MarqueeTitle'
import PositionMenu from '../../components/PositionMenu'
import { CrossoverTags } from '../../components/CrossoverTags'
import { ThreadTagChips } from '../../components/Tags/ThreadTagChips'
import type { DependencyGroupSummary } from '../../services/api-dependency-groups'
import type { BlockingDependency, ThreadListItem } from '../../types'
import QueueThreadActions from './QueueThreadActions'
import QueueMappingHealthIndicator from './QueueMappingHealthIndicator'
import QueueMapSeriesDialog from '../../components/QueueMapSeriesDialog'
import QueueNextIssueCard from './QueueNextIssueCard'
import QueueIssueSheet from './QueueIssueSheet'
import { useQueueIssueSheetHistory } from './useQueueIssueSheetHistory'
import type { QueueIssueSheetRequest } from './useQueueIssueSheet'
import QueueMaintenanceIssues from './QueueMaintenanceIssues'
import { ComicIssueCover } from '../../components/ComicIssueCard'
import { ReadingListReferenceLinks } from '../../components/ReadingListReferenceLinks'
import type { ReadingListReference } from '../../utils/readingListReferences'
import { useResponsive } from '../../utils/responsive'
import { seriesMetadataParts } from './queueSeriesMetadata'

interface QueueThreadCardProps {
  thread: ThreadListItem
  index: number
  isBlocked: boolean
  blockingDependencies: BlockingDependency[]
  readingBoundary?: BoundaryExplanation
  boundaryPending?: boolean
  /**
   * Crossover memberships resolved by the owning list view.
   *
   * The card is deliberately presentational: it never fetches. QueuePage owns
   * one batched crossover request for the whole visible thread set and hands the
   * per-thread slice down, because a self-fetching card turns every rendered
   * row into its own request (issue #2979).
   */
  crossoverGroups: DependencyGroupSummary[]
  crossoverGroupsLoading: boolean
  crossoverGroupsError: boolean
  isDragOver: boolean
  snoozeLabel: string
  snoozeDisabled: boolean
  onCardClick: () => void
  onDragStart: React.DragEventHandler<HTMLElement>
  onDragEnd: React.DragEventHandler<HTMLElement>
  onDragOver: React.DragEventHandler<HTMLElement>
  onDrop: React.DragEventHandler<HTMLElement>
  onSnooze: () => void
  onMoveToFront: () => void
  onMoveToBack: () => void
  onReposition: () => void
  onEdit: () => void
  onDependencies: () => void
  onMigrate?: () => void
  onDelete: () => void
  onRemoveFromQueue?: () => void
  /**
   * Page-owned phone sheet opener (#6666). When supplied, the exact-issue
   * sheet lives above the list so it survives this row leaving the active
   * filter after a cover repair; the card-local sheet below remains only
   * for standalone rendering without a page owner.
   */
  onOpenIssueSheet?: (request: QueueIssueSheetRequest, origin: HTMLElement | null) => void
  positionActionsAvailable?: boolean
  sortBy?: 'position' | 'alphabetical' | 'created'
  recoveryLinks?: readonly RecoveryLink[]
  /**
   * Exact Reading List memberships for this comic, from the owner's one
   * batched boundary read. The card stays presentational and never fetches.
   */
  readingListReferences?: readonly ReadingListReference[]
}

export default function QueueThreadCard({
  thread,
  index,
  isBlocked,
  blockingDependencies,
  readingBoundary,
  boundaryPending,
  crossoverGroups,
  crossoverGroupsLoading,
  crossoverGroupsError,
  isDragOver,
  snoozeLabel,
  snoozeDisabled,
  onCardClick,
  onDragStart,
  onDragEnd,
  onDragOver,
  onDrop,
  onSnooze,
  onMoveToFront,
  onMoveToBack,
  onReposition,
  onEdit,
  onDependencies,
  onMigrate,
  onDelete,
  onRemoveFromQueue,
  onOpenIssueSheet,
  positionActionsAvailable = true,
  sortBy = 'position',
  recoveryLinks = [],
  readingListReferences = [],
}: QueueThreadCardProps) {
  // `total_issues` is optional in the generated list item; absent and null
  // both mean the thread has no known issue total.
  const isMigrated = thread.total_issues != null
  const canonicalBlockerLabels =
    readingBoundary?.blockers?.flatMap((blocker) => blocker.waiting_on?.map((issue) => issue.label) ?? []) ?? []
  // Default deployments get no canonical blockers, so the lock tooltip keeps
  // naming the legacy batch's requirements instead of falling back to generic
  // copy (#4025).
  const blockerLabels =
    canonicalBlockerLabels.length > 0
      ? canonicalBlockerLabels
      : blockingDependencies.map((dependency) => dependency.label)

  // Interactive controls inside a Queue card must not open Thread Detail.
  const isInteractiveTarget = (target: EventTarget | null, card: HTMLDivElement) => {
    const interactive = target instanceof Element
      ? target.closest('button, a, input, select, textarea, summary, [role="button"], [role="link"]')
      : null
    return interactive !== null && interactive !== card
  }

  const handleCardClick = (event: React.MouseEvent<HTMLDivElement>) => {
    if (isInteractiveTarget(event.target, event.currentTarget)) {
      return
    }
    onCardClick()
  }

  const handleCardKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget || (event.key !== 'Enter' && event.key !== ' ')) {
      return
    }
    event.preventDefault()
    onCardClick()
  }

  const [repairOpen, setRepairOpen] = useState(false)
  const [issueCardOpen, setIssueCardOpen] = useState(false)
  const [maintenanceOpen, setMaintenanceOpen] = useState(false)
  const { isMobile } = useResponsive()
  const issueSheetHistory = useQueueIssueSheetHistory()
  const issueSheetOriginRef = useRef<HTMLElement | null>(null)
  const maintenance = thread.maintenance
  const hasMaintenanceMatches = (maintenance?.affected_issue_count ?? 0) > 0

  // On phones the exact-issue detail opens as a sheet over the gallery; on
  // wider layouts it stays the inline row section (#6643, desktop is #6665).
  const openIssuePanel = (origin: HTMLElement | null) => {
    if (isMobile) {
      issueSheetOriginRef.current = origin
      issueSheetHistory.begin(() => setIssueCardOpen(false))
    }
    setIssueCardOpen(true)
  }

  // A phone sheet owned by the Queue page (#6666) lives above the list so it
  // survives this row leaving the active filter. Both row controls route
  // through here: on phones they delegate to that owner instead of opening the
  // card-local copy, which would unmount with the removed row.
  const openIssueSheet = (origin: HTMLElement | null) => {
    if (isMobile && onOpenIssueSheet) {
      onOpenIssueSheet(
        {
          threadId: thread.id,
          threadTitle: thread.title,
          issuesRemaining: thread.issues_remaining,
          onMigrate,
        },
        origin,
      )
      return
    }
    openIssuePanel(origin)
  }

  const closeIssuePanel = () => {
    issueSheetHistory.end()
    setIssueCardOpen(false)
  }

  const handleRepairMapped = () => {
    setRepairOpen(false)
    // Queue pages refresh through the shared series-mapping commit hook, so the
    // mapping indicator updates without a hard reload or a manual refetch here.
  }

  return (
    <>
    <div
      data-testid="queue-thread-item"
      data-scroll-anchor={`thread-${thread.id}`}
      data-issue-card-open={issueCardOpen ? '' : undefined}
      className="queue-thread-card group relative flex h-full min-w-0 flex-col overflow-hidden rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] cursor-pointer transition-colors hover:bg-[var(--theme-bg-hover)] hover:border-[var(--theme-comic-accent)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] focus-visible:ring-inset"
      role="link"
      tabIndex={0}
      aria-label={`Open ${thread.title} details`}
      onClick={handleCardClick}
      onKeyDown={handleCardKeyDown}
      onDragOver={onDragOver}
      onDrop={onDrop}
    >
      {isDragOver && (
        <div
          data-testid="queue-thread-drag-over"
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 z-10 bg-[var(--theme-comic-accent)]/10"
        />
      )}
      {/* Cover is the primary surface; metadata and controls stay compact below it. */}
      <div className="relative">
        <ComicIssueCover
          coverImageUrl={thread.series_cover_image_url ?? null}
          threadTitle={thread.title}
          issueNumber={thread.next_unread_issue_number ? String(thread.next_unread_issue_number) : ''}
          variant="standard"
          frameClassName="w-full rounded-none border-0"
          frameStyle={{ aspectRatio: '2 / 3' }}
          testId="queue-thread-series-cover"
          placeholderTestId="queue-thread-series-cover-placeholder"
        />
        <div className="pointer-events-none absolute inset-x-0 top-0 flex items-start justify-between gap-2 p-2">
          <span className="rounded-md border border-[var(--theme-border)] bg-[var(--theme-bg-nav)]/90 px-2 py-1 text-[11px] font-black tabular-nums text-[var(--theme-text-muted)]">
            #{thread.queue_position ?? index + 1}
          </span>
          {isBlocked && (
            <span className="rounded-md border border-[var(--theme-continuity-accent)]/40 bg-[var(--theme-bg-nav)]/90 px-2 py-1 text-[10px] font-black uppercase tracking-wider text-[var(--theme-continuity-accent)]">
              Blocked
            </span>
          )}
        </div>
        {positionActionsAvailable && sortBy === 'position' && (
          <Tooltip content="Drag to reorder within the queue.">
            <button
              type="button"
              className="absolute bottom-2 left-2 flex h-11 w-11 items-center justify-center rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-nav)]/90 text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)]"
              draggable
              onDragStart={onDragStart}
              onDragEnd={onDragEnd}
              aria-label="Drag to reorder"
            >
              <Bars3Icon className="h-5 w-5" aria-hidden="true" />
            </button>
          </Tooltip>
        )}
      </div>
      <div className="flex min-w-0 flex-1 flex-col gap-2 p-3">
          <div className="flex min-w-0 items-center gap-2">
            <button
              type="button"
              className="min-w-24 flex-1 text-left"
              onClick={onCardClick}
              aria-label={`Open ${thread.title}`}
              title={thread.title}
            >
              <MarqueeTitle title={thread.title} />
            </button>
            {isBlocked && (
              <Tooltip content={blockerLabels[0] ?? 'Waiting for reading requirements'}>
                <LockClosedIcon className="h-4 w-4 text-[var(--theme-continuity-accent)]" role="img" aria-label="Blocked series" />
              </Tooltip>
            )}
          </div>
          <div
            className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1"
            data-testid="queue-series-metadata"
          >
            {thread.series_metadata != null ? (
              <>
                <span className="sr-only">Series metadata: </span>
                {thread.series_metadata.year == null &&
                thread.series_metadata.volume == null &&
                thread.series_metadata.publisher == null ? (
                  <span className="text-xs text-[var(--theme-text-dim)]">
                    No confirmed metadata
                  </span>
                ) : (
                  seriesMetadataParts(thread.series_metadata).map((part, partIndex) => (
                    <Fragment key={part.key}>
                      {partIndex > 0 && (
                        <span
                          className="text-xs text-[var(--theme-text-muted)]"
                          aria-hidden="true"
                        >
                          {' · '}
                        </span>
                      )}
                      <span
                        className={
                          part.known
                            ? 'text-xs text-[var(--theme-text-muted)]'
                            : 'text-xs text-[var(--theme-text-dim)]'
                        }
                      >
                        {part.label}
                      </span>
                    </Fragment>
                  ))
                )}
              </>
            ) : (
              <span className="text-xs text-[var(--theme-text-dim)]" data-testid="series-unmapped">
                Unmapped series
              </span>
            )}
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1">
            {thread.comicvine_mapping != null && (
              <QueueMappingHealthIndicator
                mapping={thread.comicvine_mapping}
                onMapSeries={() => setRepairOpen(true)}
              />
            )}
            {hasMaintenanceMatches && maintenance && (
              <button
                type="button"
                aria-expanded={maintenanceOpen}
                aria-controls={`queue-maintenance-${thread.id}`}
                onClick={() => setMaintenanceOpen((open) => !open)}
                className="min-h-11 rounded-lg px-2 text-xs font-bold text-[var(--theme-primary-action)] hover:underline"
                data-testid="queue-maintenance-toggle"
              >
                {maintenanceOpen
                  ? 'Hide matching comics'
                  : maintenance.affected_issue_count === 1
                    ? 'Show 1 matching comic'
                    : `Show ${maintenance.affected_issue_count} matching comics`}
              </button>
            )}
            {thread.issues_remaining !== null && (
              <span className="text-sm font-medium text-[var(--theme-text-muted)]">
                {`${thread.issues_remaining} issue${thread.issues_remaining === 1 ? '' : 's'} remaining`}
              </span>
            )}
            {isMigrated && thread.issues_remaining != null && thread.issues_remaining > 0 && (
              <button
                type="button"
                aria-expanded={issueCardOpen}
                aria-controls={isMobile ? undefined : `queue-issue-actions-${thread.id}`}
                onClick={(event) => {
                  if (issueCardOpen) closeIssuePanel()
                  else openIssuePanel(event.currentTarget)
                }}
                className="min-h-11 rounded-lg px-2 text-xs font-bold text-[var(--theme-primary-action)] hover:underline"
              >
                {issueCardOpen && !isMobile ? 'Hide issue actions' : 'Read / Rate / Map issue'}
              </button>
            )}
          </div>
          <ThreadTagChips
            tags={thread.tags}
            label={`Tags for ${thread.title}`}
            className="mt-1.5"
          />
          {thread.notes && <p className="mt-1.5 text-xs text-[var(--theme-text-muted)] [overflow-wrap:anywhere] break-words">{thread.notes}</p>}
          <div className="mt-1.5">
            {crossoverGroupsLoading ? (
              <p className="text-xs text-[var(--theme-text-dim)]">Loading crossovers…</p>
            ) : crossoverGroupsError ? (
              <p className="text-xs text-[var(--theme-error)]">Crossovers unavailable</p>
            ) : (
              <CrossoverTags groups={crossoverGroups} label={`Crossovers for ${thread.title}`} />
            )}
          </div>
          {!isBlocked && (
            <div className="mt-1.5">
              <ReadingListReferenceLinks
                references={readingListReferences}
                heading="Reading orders"
              />
            </div>
          )}
          {isBlocked && (
            <div
              data-testid="queue-thread-blocked-detail"
              className="mt-2 w-full rounded-lg border border-[var(--theme-continuity-accent)]/20 bg-[var(--theme-continuity-accent)]/10 px-3 py-2 text-left text-xs text-[var(--theme-text-muted)]"
            >
              <ReadingBoundaryExplanation
                compact
                showNext={false}
                explanation={readingBoundary}
                isPending={boundaryPending}
                fallback={
                  <>
                    {blockingDependencies[0] ? (
                      <p>
                        Read <Link
                          to={`/thread/${blockingDependencies[0].thread_id}`}
                          aria-label={`Read required issue: ${blockingDependencies[0].label}`}
                          className="text-[var(--theme-continuity-accent)] underline"
                        >{blockingDependencies[0].label}</Link> first.
                      </p>
                    ) : <p>{thread.blocking_reasons?.[0] ?? 'Waiting for reading requirements'}</p>}
                    <details className="mt-1">
                      <summary className="cursor-pointer font-semibold">Show all reading requirements</summary>
                      <EligibilityExplanation
                        isBlocked={isBlocked}
                        reasons={thread.blocking_reasons}
                        dependencies={blockingDependencies}
                      />
                    </details>
                    <button
                      type="button"
                      onClick={onDependencies}
                      aria-label={`View dependencies for ${thread.title}`}
                      className="min-h-11 text-sm font-semibold text-[var(--theme-continuity-accent)]"
                    >
                      Manage prerequisites
                    </button>
                  </>
                }
              />
              <RecoveryActionLinks links={recoveryLinks} />
              {isBlocked && <p className="mt-1 text-[var(--theme-text-dim)]">Automatic Roll waits for prerequisites, but you can still read an exact issue manually.</p>}
            </div>
          )}
          <div className="mt-auto flex flex-wrap items-center gap-2 pt-1">
            <QueueThreadActions
              title={thread.title}
              onRead={(origin) => openIssuePanel(origin)}
            />
            <PositionMenu
              thread={thread}
              onMoveToFront={() => onMoveToFront()}
              onReposition={() => onReposition()}
              onMoveToBack={() => onMoveToBack()}
              onEdit={() => onEdit()}
              onDependencies={() => onDependencies()}
              onDelete={() => onDelete()}
              onRemoveFromQueue={onRemoveFromQueue}
              positionActionsAvailable={positionActionsAvailable}
              snoozeLabel={snoozeLabel}
              snoozeDisabled={snoozeDisabled}
              onSnooze={onSnooze}
              sortBy={sortBy}
            />
          </div>
        </div>
    </div>
    {maintenanceOpen && maintenance && (
      <section
        id={`queue-maintenance-${thread.id}`}
        aria-label={`Matching comics in ${thread.title}`}
        className="mx-3 mb-3 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3"
      >
        <QueueMaintenanceIssues
          threadTitle={thread.title}
          maintenance={maintenance}
        />
      </section>
    )}
    {issueCardOpen && !isMobile && (
      <section
        id={`queue-issue-actions-${thread.id}`}
        aria-label={`Exact issue actions for ${thread.title}`}
        className="mx-3 mb-3 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3"
      >
        <QueueNextIssueCard threadId={thread.id} threadTitle={thread.title} issuesRemaining={thread.issues_remaining} onMigrate={onMigrate} />
      </section>
    )}
    {isMobile && (
      <QueueIssueSheet
        isOpen={issueCardOpen}
        threadId={thread.id}
        threadTitle={thread.title}
        issuesRemaining={thread.issues_remaining}
        onMigrate={onMigrate}
        onClose={closeIssuePanel}
        returnFocusRef={issueSheetOriginRef}
      />
    )}
    <QueueMapSeriesDialog
      isOpen={repairOpen}
      threadId={thread.id}
      threadTitle={thread.title}
      onClose={() => setRepairOpen(false)}
      onMapped={handleRepairMapped}
    />
    </>
  )
}
