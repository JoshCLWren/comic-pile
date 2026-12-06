import { useState, useMemo } from 'react'
import { useNavigate } from 'react-router-dom'
import type { ReadingOrder } from '../../../services/api-reading-orders'
import type { ConnectedThreadInfo, ReaderContextResponse } from '../../../types'
import type { RatingThread } from '../types'
import ContinuityCorrectionDialog from '../../../components/ContinuityCorrectionDialog'
import { ReadingOrderGroups } from './ReadingOrderGroups'
import { ReadingRouteExplanation } from './ReadingRouteExplanation'
import { ReadingPathPanel } from './ReadingPathPanel'
import { readingContextType } from '../readingContextTypography'
import { hasReadingContextContent } from '../readingContextContent'
import { ReadingContextStatusCard } from './ReadingContextStatusCard'
import CompactIssueCardTrigger from '../../../components/CompactIssueCardTrigger'
import { useIssueCards, indexIssueCards } from '../../../hooks/useIssueCards'

interface ReadingContextPillarProps {
  activeRatingThread: RatingThread | null
  readingOrders: ReadingOrder[]
  connectedThreads: ConnectedThreadInfo[]
  onRefreshThread: (options?: { forceRefresh?: boolean }) => Promise<void> | void
  rolledResult: number | null
  currentDie: number
  readerContext: ReaderContextResponse | null
  isReaderContextLoading: boolean
  readerContextError: string | null
}

function ratingToStars(rating: number | null): string {
  if (rating === null) return ''
  const fullStars = Math.floor(rating)
  const hasHalf = rating % 1 >= 0.5
  return '★'.repeat(fullStars) + (hasHalf ? '½' : '')
}

function relationLabel(relation: 'previous' | 'current' | 'next' | 'future', seriesName: string | null): string {
  switch (relation) {
    case 'previous':
      return seriesName ? `Earlier in ${seriesName}` : 'Earlier in this series'
    case 'current':
      return 'You are here'
    case 'next':
      return 'Next up'
    case 'future':
      return seriesName ? `Later in ${seriesName}` : 'Later in this series'
  }
}

function EdgeEndpoint({
  label,
  fallbackLabel,
  threadId,
  onOpen,
}: {
  label: string | null
  fallbackLabel: string
  threadId: number | null
  onOpen: (threadId: number) => void
}) {
  const endpointStyle = readingContextType('primaryValue')
  if (threadId === null) {
    return (
      <span className="min-w-0 break-words font-mono text-[var(--theme-text-primary)]" style={endpointStyle}>
        {label ?? fallbackLabel}
      </span>
    )
  }
  return (
    <button
      type="button"
      className="inline-flex min-h-6 items-center break-words text-left font-mono underline decoration-dotted underline-offset-2 text-[var(--theme-text-primary)]"
      style={endpointStyle}
      onClick={() => onOpen(threadId)}
      aria-label={`Open series for ${label ?? fallbackLabel}`}
    >
      {label ?? fallbackLabel}
    </button>
  )
}

export function ReadingContextPillar({
  activeRatingThread,
  readingOrders,
  connectedThreads,
  onRefreshThread,
  rolledResult,
  currentDie,
  readerContext,
  isReaderContextLoading,
  readerContextError,
}: ReadingContextPillarProps) {
  const [isContinuityDialogOpen, setIsContinuityDialogOpen] = useState(false)
  const [isRouteExplanationOpen, setIsRouteExplanationOpen] = useState(false)
  const [expandedIssueId, setExpandedIssueId] = useState<number | null>(null)
  const navigate = useNavigate()
  const threadTitle = activeRatingThread?.title ?? 'Loading…'
  const issueNumber = activeRatingThread?.next_issue_number ?? activeRatingThread?.issue_number ?? null
  const issueId = activeRatingThread?.issue_id ?? activeRatingThread?.next_issue_id

  const seriesName = useMemo(
    () => readerContext ? (() => {
      const context = readerContext
      return context.series.series_name ?? null
    })() : null,
    [readerContext],
  )

  const currentIssue = useMemo(
    () => readerContext?.local_chain.issues.find(i => i.relation === 'current') ?? null,
    [readerContext],
  )
  const previousIssues = useMemo(
    () => readerContext?.local_chain.issues.filter(i => i.relation === 'previous') ?? [],
    [readerContext],
  )
  const nextIssues = useMemo(
    () => readerContext?.local_chain.issues.filter(i => i.relation === 'next' || i.relation === 'future') ?? [],
    [readerContext],
  )
  const cards = useIssueCards((readerContext?.local_chain.issues ?? []).map((issue) => issue.issue_id).filter((id) => Number.isInteger(id) && id > 0))
  const cardsByIssue = indexIssueCards(cards.data)
  const dependencyEdges = useMemo(() => readerContext?.local_chain.edges.filter(e => e.kind === 'dependency') ?? [], [readerContext])
  const continuityEdges = useMemo(() => readerContext?.local_chain.edges.filter(e => e.kind === 'continuity') ?? [], [readerContext])
  const currentIssueId = readerContext?.issue_id ?? null
  const dependencyHeading = useMemo(() => {
    if (dependencyEdges.length === 0) return null
    if (dependencyEdges.every(e => e.target_issue_id === currentIssueId)) return 'Blocked by:'
    if (dependencyEdges.every(e => e.source_issue_id === currentIssueId)) return 'Blocks:'
    return 'Prerequisites:'
  }, [dependencyEdges, currentIssueId])

  const openCurrentThread = () => {
    if (activeRatingThread) navigate(`/thread/${activeRatingThread.id}`)
  }
  const openCrossover = (crossoverId: number) => {
    navigate(`/crossovers/${crossoverId}`)
  }
  const openThread = (threadId: number) => navigate(`/thread/${threadId}`)

  const renderEdgeExplanation = (edge: { explanation: string | null; note: string | null }) => {
    const copy = edge.explanation ?? (edge.note ? edge.note : null)
    if (!copy) return null
    return (
      <div
        className="break-words italic text-[var(--theme-text-muted)]"
        style={readingContextType('bodyCopy')}
      >
        {copy}
      </div>
    )
  }

  const hasContent = hasReadingContextContent(readingOrders, connectedThreads, readerContext)

  if (!hasContent) {
    if (isReaderContextLoading) {
      return <ReadingContextStatusCard isLoading error={readerContextError} />
    }
    if (readerContextError) {
      return <ReadingContextStatusCard isLoading={false} error={readerContextError} />
    }
    return null
  }

  return (
    <div className="w-full space-y-4">
      <div className="flex items-center justify-between gap-2 border-b-2 pb-2" style={{ borderColor: 'var(--theme-continuity-accent)' }}>
        <span
          className="font-black uppercase tracking-[0.14em] text-[var(--theme-text-muted)]"
          style={readingContextType('panelLabel')}
        >
          Reading Context
        </span>
      </div>
      {readerContext && (
        <ReadingPathPanel
          context={readerContext}
          fallbackAnchorLabel={`${threadTitle}${issueNumber != null ? ` #${issueNumber}` : ''}`}
          onOpenThread={openThread}
        />
      )}

      <section
        className="grid grid-cols-1 gap-y-3 border-b border-[var(--theme-border)] pb-3 md:grid-cols-2 md:gap-x-6"
        data-testid="roll-stats-section"
      >
        <div className="min-w-0">
          <div
            className="font-bold uppercase tracking-wider text-[var(--theme-text-muted)]"
            style={readingContextType('statLabel')}
          >
            Roll Result
          </div>
          <div
            className="mt-1 font-mono font-bold text-[var(--theme-comic-accent)]"
            style={readingContextType('statValue')}
          >
            {(rolledResult !== null && currentDie !== null) ? `Rolled ${rolledResult} on d${currentDie}` : '—'}
          </div>
        </div>

        <div className="min-w-0">
          <div
            className="font-bold uppercase tracking-wider text-[var(--theme-text-muted)]"
            style={readingContextType('statLabel')}
          >
            Series Progress
          </div>
          <ReadingOrderGroups
            threadId={activeRatingThread?.id}
            className="mt-1 font-mono font-bold text-[var(--theme-comic-accent)]"
          />
        </div>
      </section>

      {readerContext && seriesName && (
        <section aria-labelledby="local-series-heading" className="rounded-2xl border border-[var(--theme-continuity-accent)]/30 bg-[var(--theme-continuity-accent)]/10 p-4">
          <div className="mb-3 flex items-center justify-between gap-2">
            <h3
              id="local-series-heading"
              className="font-bold text-[var(--theme-text-primary)]"
              style={readingContextType('sectionHeading')}
            >
              Where you are in {seriesName}
            </h3>
          </div>

          <div className="space-y-2" role="list" aria-label="Series issues">
            {[...previousIssues, ...(currentIssue ? [currentIssue] : []), ...nextIssues].map((issue) => {
              const isCurrent = issue.relation === 'current'
              const isPrevious = issue.relation === 'previous'
              const isExpanded = expandedIssueId === issue.issue_id
              const detailId = `chain-issue-context-${issue.issue_id}`
              const toggleContext = () => setExpandedIssueId(isExpanded ? null : issue.issue_id)
              return (
                <div
                  key={issue.issue_id}
                  role="listitem"
                  className={isCurrent ? 'border-l-2 border-l-solid border-l-[var(--theme-continuity-accent)] pl-3' : 'pl-5'}
                >
                  <button
                    type="button"
                    className={`flex w-full items-center gap-3 py-0.5 text-left ${isExpanded ? 'cursor-default' : 'group cursor-pointer'}`}
                    onClick={toggleContext}
                    aria-expanded={isExpanded}
                    aria-controls={detailId}
                    aria-label={`${isExpanded ? 'Hide' : 'Show'} context for ${seriesName} issue ${issue.issue_number}`}
                  >
                    <div className="h-2.5 w-2.5 flex-shrink-0 rounded-full" style={{
                      backgroundColor: isCurrent ? 'var(--theme-continuity-accent)' :
                                  isPrevious ? 'color-mix(in srgb, var(--theme-continuity-accent) 30%, transparent)' :
                                  'color-mix(in srgb, var(--theme-continuity-accent) 10%, transparent)'
                    }}></div>

                    <div className="min-w-0 flex-1">
                      <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
                        <span
                          className="min-w-0 break-words font-mono text-[var(--theme-text-primary)]"
                          style={readingContextType('primaryValue')}
                        >
                          {issue.issue_number}
                        </span>
                        {isPrevious && issue.rating !== null && (
                          <span
                            className="whitespace-nowrap text-[var(--theme-personal-accent)]"
                            style={readingContextType('metaLabel')}
                            aria-label={`Your rating: ${issue.rating} stars`}
                          >
                            {ratingToStars(issue.rating)}
                          </span>
                        )}
                        {isCurrent && (
                          <span
                            className="whitespace-nowrap font-bold uppercase tracking-wider text-[var(--theme-comic-accent)]"
                            style={readingContextType('statLabel')}
                          >
                            You are here
                          </span>
                        )}
                      </div>
                    </div>
                  </button>

                  {Number.isInteger(issue.issue_id) && issue.issue_id > 0 && cardsByIssue.has(issue.issue_id) && (
                  <CompactIssueCardTrigger
                    issueId={issue.issue_id}
                    card={cardsByIssue.get(issue.issue_id) ?? null}
                    threadTitle={seriesName ?? threadTitle}
                    issueNumber={issue.issue_number}
                    status={issue.status === 'read' ? 'read' : 'unread'}
                    rating={issue.rating}
                    actionLabel="Read directly"
                  />
                  )}
                  {isExpanded && (
                    <div
                      id={detailId}
                      className="mt-1 mb-1 ml-4 space-y-1.5 rounded-xl p-2.5"
                      style={{ border: '1px solid color-mix(in srgb, var(--theme-continuity-accent) 25%, transparent)', backgroundColor: 'color-mix(in srgb, var(--theme-continuity-accent) 7%, transparent)' }}
                      aria-label={`Context for ${seriesName} issue ${issue.issue_number}`}
                    >
                      <p
                        className="text-[9px] font-black uppercase tracking-[0.14em]"
                        style={{ color: 'var(--theme-continuity-accent)' }}
                      >
                        {relationLabel(issue.relation, seriesName)}
                      </p>
                      <p className="text-[10px] text-[var(--theme-text-muted)]">
                        Issue {issue.issue_number} · {issue.status === 'read' ? 'Already read' : 'Not read yet'}
                        {isPrevious && issue.rating !== null ? ` · Your rating: ${ratingToStars(issue.rating)}` : ''}
                      </p>
                      {issue.crossover_memberships.length > 0 && (
                        <div className="flex flex-wrap gap-1" aria-label={`Crossovers for issue ${issue.issue_number}`}>
                          {issue.crossover_memberships.map((membership) => (
                            <button
                              key={membership.id}
                              type="button"
                              className="inline-flex min-h-6 items-center rounded-full px-2 font-bold transition focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
                              style={{
                                ...readingContextType('chipLabel'),
                                border: '1px solid color-mix(in srgb, var(--theme-continuity-accent) 40%, transparent)',
                                backgroundColor: 'color-mix(in srgb, var(--theme-continuity-accent) 12%, transparent)',
                                color: 'var(--theme-continuity-accent)',
                              }}
                              onClick={() => openCrossover(membership.id)}
                              aria-label={`Open ${membership.name} crossover`}
                            >
                              {membership.name}
                            </button>
                          ))}
                        </div>
                      )}
                      {isCurrent && activeRatingThread && (
                        <button
                          type="button"
                          className="inline-flex min-h-6 items-center rounded-lg px-2 font-black transition focus:ring-2"
                          style={{
                            ...readingContextType('chipLabel'),
                            border: '1px solid color-mix(in srgb, var(--theme-continuity-accent) 40%, transparent)',
                            backgroundColor: 'color-mix(in srgb, var(--theme-continuity-accent) 9%, transparent)',
                            color: 'var(--theme-continuity-accent)',
                          }}
                          onClick={openCurrentThread}
                          aria-label={`Open ${threadTitle}`}
                        >
                          Open {threadTitle}
                        </button>
                      )}
                    </div>
                  )}
                </div>
              )
            })}
          </div>
        </section>
      )}

      {isReaderContextLoading && !readerContext ? (
        <ReadingContextStatusCard isLoading error={readerContextError} />
      ) : readerContextError && !readerContext ? (
        <ReadingContextStatusCard isLoading={false} error={readerContextError} />
      ) : null}

      {readerContext && (dependencyEdges.length > 0 || continuityEdges.length > 0) && (
        <section aria-labelledby="dependency-edges-heading" className="rounded-2xl border border-[var(--theme-continuity-accent)]/30 bg-[var(--theme-continuity-accent)]/10 p-4">
          <div className="mb-3 flex items-center justify-between gap-2">
            <h3
              id="dependency-edges-heading"
              className="font-bold text-[var(--theme-text-primary)]"
              style={readingContextType('sectionHeading')}
            >
              Your Reading Boundaries
            </h3>
          </div>

          <div className="space-y-3">
            {dependencyEdges.length > 0 && (
              <div className="space-y-2">
                <div
                  className="font-bold uppercase tracking-wider text-[var(--theme-text-muted)]"
                  style={readingContextType('statLabel')}
                >
                  {dependencyHeading}
                </div>
                {dependencyEdges.map((edge) => (
                  <div
                    key={`dependency-${edge.id}`}
                    className="flex items-start gap-3 rounded-lg px-3 py-2"
                    style={{
                      borderLeft: '3px solid var(--theme-continuity-accent)',
                      backgroundColor: 'color-mix(in srgb, var(--theme-continuity-accent) 5%, transparent)'
                    }}
                  >
                    <div className="mt-1 h-2.5 w-2.5 flex-shrink-0 rounded-full" style={{ backgroundColor: 'var(--theme-continuity-accent)' }}></div>
                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                        <EdgeEndpoint
                          label={edge.source_label}
                          fallbackLabel={`#${edge.source_issue_id}`}
                          threadId={edge.source_thread_id}
                          onOpen={openThread}
                        />
                        <span className="text-[var(--theme-text-muted)]" aria-hidden="true">→</span>
                        <EdgeEndpoint
                          label={edge.target_label}
                          fallbackLabel={`#${edge.target_issue_id}`}
                          threadId={edge.target_thread_id}
                          onOpen={openThread}
                        />
                      </div>
                      {renderEdgeExplanation(edge)}
                    </div>
                  </div>
                ))}
              </div>
            )}

            {continuityEdges.length > 0 && (
              <div className="space-y-2">
                <div
                  className="font-bold uppercase tracking-wider text-[var(--theme-text-muted)]"
                  style={readingContextType('statLabel')}
                >
                  {continuityEdges.length === 1 ? 'Continuity:' : 'Continuity edges:'}
                </div>
                {continuityEdges.map((edge) => (
                  <div
                    key={`continuity-${edge.id}`}
                    className="flex items-start gap-3 rounded-lg px-3 py-2"
                    style={{
                      borderLeft: '3px solid var(--theme-continuity-accent)',
                      backgroundColor: 'color-mix(in srgb, var(--theme-continuity-accent) 5%, transparent)'
                    }}
                  >
                    <div className="mt-1 h-2.5 w-2.5 flex-shrink-0 rounded-full" style={{ backgroundColor: 'var(--theme-continuity-accent)' }}></div>
                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                        <EdgeEndpoint
                          label={edge.source_label}
                          fallbackLabel={`#${edge.source_issue_id}`}
                          threadId={edge.source_thread_id}
                          onOpen={openThread}
                        />
                        <span className="text-[var(--theme-text-muted)]" aria-hidden="true">↝</span>
                        <EdgeEndpoint
                          label={edge.target_label}
                          fallbackLabel={`#${edge.target_issue_id}`}
                          threadId={edge.target_thread_id}
                          onOpen={openThread}
                        />
                      </div>
                      {renderEdgeExplanation(edge)}
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        </section>
      )}

      {readingOrders.length > 0 ? (
        <section aria-labelledby="routes-heading" className="space-y-2">
          <div className="flex items-center justify-between gap-2">
            <h3
              id="routes-heading"
              className="font-bold uppercase tracking-wider text-[var(--theme-text-muted)]"
              style={readingContextType('statLabel')}
            >
              Your Reading Paths
            </h3>
          </div>
          <div className="grid gap-2 md:grid-cols-2">
            {readingOrders.map((order) => {
              const routeProgress = order.total_items > 0
                ? Math.round((order.completed_items / order.total_items) * 100)
                : 0
              return (
                <article key={order.id} className="rounded-xl p-3" style={{ border: '1px solid var(--theme-border)', backgroundColor: 'var(--theme-bg-panel)' }}>
                  <div className="flex items-center justify-between gap-3">
                    <h4
                      className="min-w-0 break-words font-black text-[var(--theme-text-primary)]"
                      style={readingContextType('primaryValue')}
                    >
                      {order.name}
                    </h4>
                    <span className="shrink-0 font-bold text-[var(--theme-text-muted)]" style={readingContextType('metaLabel')}>
                      {order.completed_items}/{order.total_items}
                    </span>
                  </div>
                  <div className="mt-2 h-1.5 overflow-hidden rounded-full" style={{ backgroundColor: 'var(--theme-border)' }} aria-hidden="true">
                    <div className="h-full rounded-full" style={{ backgroundColor: 'var(--theme-primary-action)', width: `${routeProgress}%` }} />
                  </div>
                  <div className="mt-2 flex flex-wrap items-center justify-between gap-2">
                    <p className="font-bold text-[var(--theme-text-muted)]" style={readingContextType('metaLabel')}>{routeProgress}% complete</p>
                    <button
                      type="button"
                      onClick={() => setIsRouteExplanationOpen(true)}
                      className="min-h-11 rounded-lg px-3 font-black text-[var(--theme-comic-accent)] transition focus:ring-2 hover:brightness-125"
                      style={{
                        ...readingContextType('actionLabel'),
                        border: '1px solid color-mix(in srgb, var(--theme-continuity-accent) 40%, transparent)',
                        backgroundColor: 'color-mix(in srgb, var(--theme-continuity-accent) 9%, transparent)',
                      }}
                      aria-label={`Explain why ${threadTitle} ${issueNumber != null ? `#${issueNumber}` : ''} is next in ${order.name}`}
                    >
                      Explain path
                    </button>
                  </div>
                </article>
              )
            })}
          </div>
        </section>
      ) : null}

      {connectedThreads.length > 0 && activeRatingThread ? (
        <section aria-labelledby="correction-heading" className="space-y-2">
          <div className="mb-3 flex items-center justify-between gap-2">
            <h3
              id="correction-heading"
              className="font-bold uppercase tracking-wider text-[var(--theme-text-muted)]"
              style={readingContextType('statLabel')}
            >
              Continuity Correction
            </h3>
            <button
              type="button"
              onClick={() => setIsContinuityDialogOpen(true)}
              className="min-h-11 rounded-lg px-3 font-black text-[var(--theme-text-primary)] transition hover:brightness-125"
              style={{
                ...readingContextType('actionLabel'),
                border: '1px solid color-mix(in srgb, var(--theme-continuity-accent) 40%, transparent)',
                backgroundColor: 'color-mix(in srgb, var(--theme-continuity-accent) 9%, transparent)',
              }}
            >
              Correct continuity
            </button>
          </div>
        </section>
      ) : null}

      <ReadingRouteExplanation
        isOpen={isRouteExplanationOpen}
        issueId={issueId}
        issueLabel={`${threadTitle}${issueNumber != null ? ` #${issueNumber}` : ''}`}
        readingOrders={readingOrders}
        connectedThreads={connectedThreads}
        onClose={() => setIsRouteExplanationOpen(false)}
      />

      {activeRatingThread ? (
        <ContinuityCorrectionDialog
          isOpen={isContinuityDialogOpen}
          threadId={activeRatingThread.id}
          issueId={issueId}
          issueNumber={issueNumber}
          threadTitle={activeRatingThread.title}
          connectedThreads={connectedThreads}
          onClose={() => setIsContinuityDialogOpen(false)}
          onSuccess={() => {
            setIsContinuityDialogOpen(false)
            onRefreshThread()
          }}
        />
      ) : null}
    </div>
  )
}
