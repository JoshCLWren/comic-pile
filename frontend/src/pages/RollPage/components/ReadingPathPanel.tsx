import { useMemo } from 'react'
import type { ReaderContextEdge, ReaderContextResponse } from '../../../types'
import {
  buildPrerequisiteLanes,
  classifyEdgesRelativeToCurrent,
} from '../readingPath'
import { readingContextType } from '../readingContextTypography'
import CompactIssueCardTrigger from '../../../components/CompactIssueCardTrigger'
import { useIssueCards, indexIssueCards } from '../../../hooks/useIssueCards'
import type { IssueCard } from '../../../services/issueCardsApi'
import { ArrowDownIcon, CheckIcon, MapPinIcon } from '@heroicons/react/24/outline'

interface ReadingPathPanelProps {
  context: ReaderContextResponse
  /** Human label for the active issue, used when series identity is unavailable. */
  fallbackAnchorLabel: string
  onOpenThread: (threadId: number) => void
}

function EdgeEndpoint({
  label,
  threadId,
  onOpen,
}: {
  label: string | null | undefined
  threadId: number | null | undefined
  onOpen: (threadId: number) => void
}) {
  const endpointStyle = readingContextType('primaryValue')
  if (threadId == null) {
    return (
      <span className="min-w-0 break-words text-sm font-semibold text-[var(--theme-text-primary)]" style={endpointStyle}>
        {label ?? 'a missing issue'}
      </span>
    )
  }
  return (
    <button
      type="button"
      className="inline-flex min-h-6 items-center break-words text-left text-sm font-semibold underline decoration-dotted underline-offset-2 text-[var(--theme-text-primary)]"
      style={endpointStyle}
      onClick={() => onOpen(threadId)}
      aria-label={`Open series for ${label ?? 'a missing issue'}`}
    >
      {label ?? 'a missing issue'}
    </button>
  )
}

function StepStateMark({ status }: { status: string | null }) {
  if (status === 'read') {
    return (
      <span className="whitespace-nowrap font-bold text-[var(--theme-success)]" style={readingContextType('metaLabel')}>
        Already read
      </span>
    )
  }
  if (status === 'unread') {
    return (
      <span className="whitespace-nowrap font-bold text-[var(--theme-comic-accent)]" style={readingContextType('metaLabel')}>
        Not read yet
      </span>
    )
  }
  return null
}

export function ReadingPathPanel({
  context,
  fallbackAnchorLabel,
  onOpenThread,
}: ReadingPathPanelProps) {
  const seriesName = context.series.series_name
  const cards = useIssueCards(context.local_chain.edges.flatMap((edge) => [
    edge.source_issue_id, edge.target_issue_id,
  ]).filter((id) => Number.isInteger(id) && id > 0))
  const cardsByIssue = indexIssueCards(cards.data)
  const currentIssue = useMemo(
    () => context.local_chain.issues.find((issue) => issue.relation === 'current') ?? null,
    [context],
  )

  const anchorLabel = useMemo(() => {
    if (currentIssue && seriesName) return `${seriesName} #${currentIssue.issue_number}`
    return fallbackAnchorLabel
  }, [currentIssue, seriesName, fallbackAnchorLabel])

  const prerequisiteLanes = useMemo(
    () => buildPrerequisiteLanes(context.local_chain.edges, context.issue_id),
    [context],
  )
  const { fromCurrent, later: rawLater } = classifyEdgesRelativeToCurrent(
    context.local_chain.edges,
    context.issue_id,
  )
  const later = useMemo(() => {
    if (prerequisiteLanes.length === 0) return rawLater
    const prerequisiteIds = new Set(prerequisiteLanes.flatMap((lane) => lane.map((step) => step.issueId)))
    // Prerequisites that are two hops away (e.g. MM6 -> Evil1 -> current) appear in rawLater
    // but must not be rendered as downstream context or they compete with the anchored path.
    return rawLater.filter(
      (edge) =>
        !prerequisiteIds.has(edge.source_issue_id) && !prerequisiteIds.has(edge.target_issue_id),
    )
  }, [prerequisiteLanes, rawLater])


  return (
    <section
      aria-labelledby="reading-path-heading"
      className="rounded-2xl border border-[var(--theme-continuity-accent)]/30 bg-[var(--theme-continuity-accent)]/10 p-4"
    >
      <h3
        id="reading-path-heading"
        className="font-bold text-[var(--theme-text-primary)]"
        style={readingContextType('sectionHeading')}
      >
        Your Place in the Story
      </h3>


      {prerequisiteLanes.length > 0 && (
        <div className="mt-3 space-y-3" aria-label="Before this issue">
          <div
            className="font-bold uppercase tracking-wider text-[var(--theme-text-muted)]"
            style={readingContextType('statLabel')}
          >
            Before this issue
          </div>
          {prerequisiteLanes.map((lane, laneIndex) => (
            <ol
              key={lane.map((step) => step.issueId).join('-')}
              className="space-y-1"
              aria-label={
                prerequisiteLanes.length > 1
                  ? `Prerequisite path ${laneIndex + 1} of ${prerequisiteLanes.length}`
                  : undefined
              }
            >
              {lane.map((step, stepIndex) => (
                <li key={step.issueId} className="min-w-0 space-y-1">
                  {stepIndex > 0 && (
                    <div className="pl-1 text-[var(--theme-text-muted)]" aria-hidden="true">
                      <ArrowDownIcon className="h-3 w-3" />
                    </div>
                  )}
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span
                      aria-hidden="true"
                      className="flex flex-shrink-0 items-center"
                      style={{
                        color: step.status === 'read' ? 'var(--theme-success)' : 'var(--theme-comic-accent)',
                      }}
                    >
                      {step.status === 'read' ? (
                        <CheckIcon className="h-3.5 w-3.5" />
                      ) : (
                        <span className="block h-2.5 w-2.5 rounded-full border-2 border-current" />
                      )}
                    </span>
                    {Number.isInteger(step.issueId) && step.issueId > 0 && step.issueId !== context.issue_id && cardsByIssue.has(step.issueId) ? (
                      <CompactIssueCardTrigger
                        issueId={step.issueId}
                        card={cardsByIssue.get(step.issueId)}
                        threadTitle={cardsByIssue.get(step.issueId)!.thread_title}
                        issueNumber={cardsByIssue.get(step.issueId)!.issue_number}
                      />
                    ) : (
                      <EdgeEndpoint label={step.label} threadId={step.threadId} onOpen={onOpenThread} />
                    )}
                    <StepStateMark status={step.status} />
                  </div>
                  {step.explanations.map((copy) => (
                    <div
                      key={copy}
                      className="break-words pl-6 text-[var(--theme-text-muted)]"
                      style={readingContextType('bodyCopy')}
                    >
                      {copy}
                    </div>
                  ))}
                </li>
              ))}
            </ol>
          ))}
          {prerequisiteLanes.length > 1 && (
            <p className="text-[var(--theme-text-muted)]" style={readingContextType('metaLabel')}>
              All of these paths lead into {anchorLabel}.
            </p>
          )}
        </div>
      )}

      <div
        className="mt-4 flex flex-wrap items-center gap-x-2 gap-y-1 rounded-lg px-3 py-2"
        style={{
          borderLeft: '4px solid var(--theme-continuity-accent)',
          backgroundColor: 'color-mix(in srgb, var(--theme-continuity-accent) 14%, transparent)',
        }}
        data-testid="reading-path-anchor"
        aria-label={`Current issue: ${anchorLabel}`}
      >
        <MapPinIcon className="h-4 w-4 shrink-0 text-[var(--theme-continuity-accent)]" aria-hidden="true" />
        <span
          className="text-sm font-bold text-[var(--theme-text-primary)]"
          style={readingContextType('primaryValue')}
        >
          {anchorLabel}
        </span>
        <span
          className="font-bold uppercase tracking-wider text-[var(--theme-comic-accent)]"
          style={readingContextType('statLabel')}
        >
          You are here
        </span>
      </div>

      {fromCurrent.length > 0 && (
        <div className="mt-3 space-y-2" aria-label="After you read this">
          <div
            className="font-bold uppercase tracking-wider text-[var(--theme-text-muted)]"
            style={readingContextType('statLabel')}
          >
            After you read this
          </div>
          {fromCurrent.map((edge) => (
            <EdgeRow key={`from-${edge.kind}-${edge.id}`} edge={edge} onOpen={onOpenThread} cardsByIssue={cardsByIssue} activeIssueId={context.issue_id} />
          ))}
        </div>
      )}

      {later.length > 0 && (
        <div className="mt-3 space-y-2 opacity-75" aria-label="Later continuity">
          <div
            className="font-bold uppercase tracking-wider text-[var(--theme-text-muted)]"
            style={readingContextType('statLabel')}
          >
            Later continuity
          </div>
          <p className="text-[var(--theme-text-muted)]" style={readingContextType('metaLabel')}>
            These unlock after your current read — they don&apos;t block {anchorLabel}.
          </p>
          {later.map((edge) => (
            <EdgeRow key={`later-${edge.kind}-${edge.id}`} edge={edge} onOpen={onOpenThread} cardsByIssue={cardsByIssue} activeIssueId={context.issue_id} subdued />
          ))}
        </div>
      )}

      {prerequisiteLanes.length === 0 && fromCurrent.length === 0 && later.length === 0 && (
        <p className="mt-2 text-[var(--theme-text-muted)]" style={readingContextType('bodyCopy')}>
          No continuity prerequisites are recorded around {anchorLabel}.
        </p>
      )}
    </section>
  )
}

function EdgeRow({
  edge,
  onOpen,
  cardsByIssue,
  activeIssueId,
  subdued = false,
}: {
  edge: ReaderContextEdge
  onOpen: (threadId: number) => void
  cardsByIssue: Map<number, IssueCard>
  activeIssueId: number
  subdued?: boolean
}) {
  const arrow = edge.kind === 'dependency' ? '→' : '↝'
  const accent = subdued
    ? 'color-mix(in srgb, var(--theme-continuity-accent) 45%, transparent)'
    : 'var(--theme-continuity-accent)'
  const copy = edge.explanation ?? edge.note
  return (
    <div
      className={`flex items-start gap-3 rounded-lg px-3 py-2${subdued ? ' opacity-80' : ''}`}
      style={{
        borderLeft: `3px solid ${accent}`,
        backgroundColor: subdued
          ? 'var(--theme-bg-panel)'
          : 'color-mix(in srgb, var(--theme-continuity-accent) 5%, transparent)',
      }}
    >
      <div className="mt-1 h-2 w-2 flex-shrink-0 rounded-full" style={{ backgroundColor: accent }}></div>
      <div className="min-w-0 flex-1 space-y-1">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          {Number.isInteger(edge.source_issue_id) && edge.source_issue_id > 0 && edge.source_issue_id !== activeIssueId && cardsByIssue.has(edge.source_issue_id) ? (
            <CompactIssueCardTrigger
              issueId={edge.source_issue_id}
              card={cardsByIssue.get(edge.source_issue_id)}
              threadTitle={cardsByIssue.get(edge.source_issue_id)!.thread_title}
              issueNumber={cardsByIssue.get(edge.source_issue_id)!.issue_number}
            />
          ) : (
            <EdgeEndpoint label={edge.source_label} threadId={edge.source_thread_id} onOpen={onOpen} />
          )}
          <span className="text-[var(--theme-text-muted)]" aria-hidden="true">{arrow}</span>
          {Number.isInteger(edge.target_issue_id) && edge.target_issue_id > 0 && edge.target_issue_id !== activeIssueId && cardsByIssue.has(edge.target_issue_id) ? (
            <CompactIssueCardTrigger
              issueId={edge.target_issue_id}
              card={cardsByIssue.get(edge.target_issue_id)}
              threadTitle={cardsByIssue.get(edge.target_issue_id)!.thread_title}
              issueNumber={cardsByIssue.get(edge.target_issue_id)!.issue_number}
            />
          ) : (
            <EdgeEndpoint label={edge.target_label} threadId={edge.target_thread_id} onOpen={onOpen} />
          )}
        </div>
        {copy ? (
          <div className="break-words text-[var(--theme-text-muted)]" style={readingContextType('bodyCopy')}>
            {copy}
          </div>
        ) : null}
      </div>
    </div>
  )
}
