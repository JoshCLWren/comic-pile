import { useMemo, useState } from 'react'
import { Link } from 'react-router-dom'
import { useReadingPlanRecoveryPreview, useRelinkReadingPlan } from '../hooks/useReadingPlans'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'
import type { RecoveryStep } from '../services/api-reading-plan-recovery'
import {
  AuthorityPlanRecovery,
  CandidateChanges,
  RelinkFailure,
  StepNames,
} from './ReadingPlanAuthorityRecovery'
import { canonicalRecoveryIssueId } from './readingPlanRecoveryIds'
/**
 * Plan A's original list primary key was deleted. Recovery never infers authority
 * from a matching title or copies old Plan steps into a new Reading List.
 *
 * `allowLinkedRelink` also exposes the deliberate "change the source" flow for a
 * Plan that already has exactly one authority. Without it, a healthy Plan stays
 * untouched; the flag exists so a delete-blocked Reading List can send the
 * reader here instead of naming an unreachable relink control (#6625).
 */
export function ReadingPlanRecovery({
  planId,
  onRecovered,
  allowLinkedRelink = false,
}: {
  planId: number
  onRecovered: () => void
  allowLinkedRelink?: boolean
}) {
  const [selectedId, setSelectedId] = useState<number | null>(null)
  const [acknowledged, setAcknowledged] = useState(false)
  const [showSavedRefs, setShowSavedRefs] = useState(false)
  const [showFullOrder, setShowFullOrder] = useState(false)
  const recovery = useReadingPlanRecoveryPreview(planId)
  const apply = useRelinkReadingPlan(planId, onRecovered)

  // One bounded batch for the sections the reader can actually see: the saved
  // references only when that disclosure is open, and the chosen candidate's
  // diff (plus its full order only when expanded). The server returns every
  // owned list as a candidate, so batching all of them would fetch metadata
  // for the whole collection just to open recovery. Hooks run before early
  // returns so hook order stays stable.
  const previewForCards = recovery.data
  const stepIssueIds = useMemo(
    () => {
      if (!previewForCards) return []
      const ids = new Set<number>()
      const addStep = (step: RecoveryStep) => {
        const canonicalIssueId = canonicalRecoveryIssueId(step.issue_id)
        if (canonicalIssueId != null) ids.add(canonicalIssueId)
      }
      // The ambiguous flow always renders the surviving Plan references, so
      // those cards are visible from the first paint there too.
      if (previewForCards.status === 'ambiguous' || showSavedRefs) {
        for (const step of previewForCards.retained_steps) addStep(step)
      }
      const selectedCandidate = previewForCards.candidates.find(
        (candidate) => candidate.list_id === selectedId,
      )
      if (selectedCandidate) {
        for (const step of selectedCandidate.added_steps) addStep(step)
        for (const step of selectedCandidate.removed_steps) addStep(step)
        if (showFullOrder) {
          for (const step of selectedCandidate.steps) addStep(step)
        }
      }
      return [...ids]
    },
    [previewForCards, selectedId, showSavedRefs, showFullOrder],
  )
  const cardsQuery = useIssueCards(stepIssueIds, { enabled: stepIssueIds.length > 0 })
  const cardsByIssue = useMemo(() => indexIssueCards(cardsQuery.data), [cardsQuery.data])

  if (recovery.isPending) return <p role="status">Checking Reading Plan references…</p>
  if (recovery.isError || !recovery.data) {
    return <p className="text-sm text-[var(--theme-text-muted)]">
      The repair preview is unavailable. No changes were made.
    </p>
  }
  const preview = recovery.data
  if (preview.status === 'linked' && !allowLinkedRelink) return null
  if (preview.status === 'linked' || preview.status === 'ambiguous') {
    return (
      <AuthorityPlanRecovery
        preview={preview}
        variant={preview.status === 'linked' ? 'linked' : 'ambiguous'}
        selectedId={selectedId}
        onSelect={(listId) => {
          setSelectedId(listId)
          setAcknowledged(false)
          apply.reset()
        }}
        acknowledged={acknowledged}
        onAcknowledge={setAcknowledged}
        cardsByIssue={cardsByIssue}
        showFullOrder={showFullOrder}
        onToggleFullOrder={setShowFullOrder}
        apply={apply}
        onRefresh={() => void recovery.refetch()}
      />
    )
  }

  const selected = preview.candidates.find((candidate) => candidate.list_id === selectedId)
  return (
    <section
      className="mt-4 space-y-4 rounded-xl border border-[var(--theme-warning)] p-4 text-[var(--theme-text-primary)]"
      aria-label="Recover missing Reading List"
      data-testid="orphaned-plan-recovery"
    >
      <h2 className="text-lg font-bold">Recover this Reading Plan</h2>
      <p>
        This Plan still exists, but its original Reading List identity was deleted.
        The saved Plan has {preview.retained_steps.length} surviving issue references.
        Creating another list with the same name does not restore its identity.
      </p>
      <details
        open={showSavedRefs}
        onToggle={(event) => setShowSavedRefs(event.currentTarget.open)}
      >
        <summary className="cursor-pointer font-semibold">Show saved Plan references</summary>
        <StepNames steps={preview.retained_steps} cardsByIssue={cardsByIssue} />
      </details>
      <p>
        Choose an existing Reading List as the new authority, or{' '}
        <Link className="underline" to={`/continuity-plans/${planId}/edit?authoring=1`}>open the Plan authoring UI</Link>{' '}
        with the issues and order you want. This does not recover deleted issues automatically.
      </p>
      <label className="block space-y-2">
        <span className="font-semibold">Reading List to relink</span>
        <select
          className="w-full rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3"
          value={selectedId ?? ''}
          onChange={(event) => {
            setSelectedId(event.target.value ? Number(event.target.value) : null)
            setAcknowledged(false)
            apply.reset()
          }}
        >
          <option value="">Choose a Reading List</option>
          {preview.candidates.map((candidate) => (
            <option key={candidate.list_id} value={candidate.list_id}>
              {candidate.name} ({candidate.steps.length} entries)
            </option>
          ))}
        </select>
      </label>
      {selected && (
        <>
          <CandidateChanges
            candidate={selected}
            cardsByIssue={cardsByIssue}
            showFullOrder={showFullOrder}
            onToggleFullOrder={setShowFullOrder}
          />
          <label className="flex items-start gap-3">
            <input
              type="checkbox"
              className="mt-1"
              checked={acknowledged}
              onChange={(event) => setAcknowledged(event.target.checked)}
            />
            <span>
              I reviewed the differences and authorize this list as the reading-order source.
              Existing Plan snapshots, reads, ratings, and events must remain untouched.
            </span>
          </label>
          <button
            type="button"
            disabled={!acknowledged || apply.isPending}
            className="min-h-11 rounded-xl bg-[var(--theme-primary-action)] px-4 font-bold text-[var(--theme-primary-action-text)] disabled:opacity-50"
            onClick={() => void apply.mutate({
              list_id: selected.list_id,
              expected_plan_updated_at: preview.plan_updated_at,
              expected_list_updated_at: selected.list_updated_at,
              confirm: true,
            })}
          >
            {apply.isPending ? 'Relinking…' : `Relink to ${selected.name}`}
          </button>
          <RelinkFailure apply={apply} onRefresh={() => void recovery.refetch()} />
        </>
      )}
    </section>
  )
}
