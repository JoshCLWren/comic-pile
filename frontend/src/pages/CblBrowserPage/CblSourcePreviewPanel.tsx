import type { ComponentProps, ReactNode } from 'react'
import { CblAdoptionActions } from '../../components/CblAdoptionActions'
import { CblAdoptionRelationships } from '../../components/CblAdoptionRelationships'
import { CblAdoptionSummary } from '../../components/CblAdoptionSummary'
import { CblSourceHeading } from '../../components/CblSourceHeading'
import ReadingGraphSummary from '../../components/ReadingGraphSummary'
import type {
  CBLAdoptionPreview,
  CBLSourceReadingListRelationship,
} from '../../services/api-cbl-sources'
import type { ReadingGraphPreview } from '../../services/api-reading-graph'
import { hasGenuineOverlap, type ReadingGraphChoices } from '../../utils/readingGraphOverlaps'

interface CblSourcePreviewPanelProps {
  sourceTitle: string
  sourceContext?: string
  preview: CBLAdoptionPreview | null
  ownedListId: number | null
  ownedListName: string | null
  choicesRestored: boolean
  isPreviewing: boolean
  consequenceLine: string | null
  needsAttentionCount: number
  graph: ReadingGraphPreview | null
  graphUnavailable: boolean
  graphCycleErrorCount: number
  graphBusy: boolean
  overlapChoices: ReadingGraphChoices
  overlapNotice: string | null
  isCommitting: boolean
  relationships: readonly CBLSourceReadingListRelationship[] | null
  hasSavedAttempt: boolean
  actions: ComponentProps<typeof CblAdoptionActions>
  /** The Customize checklist, shown only while the reader customizes. */
  checklist: ReactNode
  onRetryGraph: () => void
  onReviewOverlaps: () => void
  onRetrySave: () => void
}

/**
 * The opened source: heading, reconcile summary, graph warnings, relationships,
 * the Add actions, and the Customize checklist.
 */
export function CblSourcePreviewPanel({
  sourceTitle,
  sourceContext = '',
  preview,
  ownedListId,
  ownedListName,
  choicesRestored,
  isPreviewing,
  consequenceLine,
  needsAttentionCount,
  graph,
  graphUnavailable,
  graphCycleErrorCount,
  graphBusy,
  overlapChoices,
  overlapNotice,
  isCommitting,
  relationships,
  hasSavedAttempt,
  actions,
  checklist,
  onRetryGraph,
  onReviewOverlaps,
  onRetrySave,
}: CblSourcePreviewPanelProps) {
  const summary = preview?.summary
  return (
    <section
      className="space-y-4 rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4"
      aria-labelledby="cbl-preview-heading"
    >
      <CblSourceHeading
        title={sourceTitle}
        context={sourceContext}
        preview={preview}
        ownedListId={ownedListId}
        ownedListName={ownedListName}
        choicesRestored={choicesRestored}
      />

      {isPreviewing && !preview && (
        <p role="status" className="text-sm text-[var(--theme-text-muted)]">
          Reconciling source…
        </p>
      )}

      {consequenceLine && (
        <p className="text-sm font-bold text-[var(--theme-text-primary)]" role="status">
          {consequenceLine}
        </p>
      )}

      {preview && summary && <CblAdoptionSummary preview={preview} needsAttentionCount={needsAttentionCount} />}

      {needsAttentionCount > 0 && (
        <p className="text-xs text-[var(--theme-warning)]">
          {summary?.unresolved_count
            ? 'Some entries need resolution before this source can be added. '
            : ''}
          {summary?.awaiting_opt_in_count
            ? 'Choose whether to include each missing comic below before adding. '
            : ''}
          {summary?.unresolved_count
            ? 'You can skip individual entries under Customize to adopt the rest.'
            : ''}
        </p>
      )}

      {graphUnavailable && (
        <p role="status" className="text-xs text-[var(--theme-warning)]">
          ComicPile could not load the reading graph, so it cannot check overlapping series
          right now.{ownedListId === null && ' You can still add this source.'}{' '}
          <button
            type="button"
            onClick={onRetryGraph}
            className="font-bold underline underline-offset-2"
          >
            Retry graph
          </button>
        </p>
      )}

      {overlapNotice && <p className="text-sm text-[var(--theme-warning)]">{overlapNotice}</p>}
      {graph && ((ownedListId === null && hasGenuineOverlap(graph)) || graphCycleErrorCount > 0) && (
        <ReadingGraphSummary
          preview={graph}
          choices={overlapChoices}
          onReview={onReviewOverlaps}
          disabled={isCommitting || ownedListId !== null}
          busy={graphBusy}
        />
      )}

      {relationships && (
        <CblAdoptionRelationships
          relationships={relationships}
        />
      )}

      {hasSavedAttempt && (
        <button type="button" className="min-h-11 font-bold underline" onClick={onRetrySave}>Retry original save</button>
      )}

      <CblAdoptionActions {...actions} />

      {checklist}
    </section>
  )
}
