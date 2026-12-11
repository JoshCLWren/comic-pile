import { useState } from 'react'
import { Link } from 'react-router-dom'
import type {
  LinkedList,
  PlanRecoveryPreview,
  RecoveryCandidate,
  RecoveryStep,
} from '../services/api-reading-plan-recovery'
import type { useRelinkReadingPlan } from '../hooks/useReadingPlans'
import CompactIssueCardTrigger from './CompactIssueCardTrigger'
import { canonicalRecoveryIssueId } from './readingPlanRecoveryIds'
import type { IssueCard } from '../services/issueCardsApi'

export function StepNames({ steps, cardsByIssue }: { steps: RecoveryStep[]; cardsByIssue: Map<number, IssueCard> }) {
  return (
    <ul className="mt-2 list-inside list-disc space-y-1 text-sm text-[var(--theme-text-muted)]">
      {steps.map((step) => {
        // Labels arrive as "Series #number"; split for a truthful identity hint
        // instead of a bare "?" issue number.
        const match = /^(?<title>.+) #(?<number>[^#]+)$/.exec(step.label)
        const title = match?.groups?.title ?? step.label
        const number = match?.groups?.number ?? '?'
        const canonicalIssueId = canonicalRecoveryIssueId(step.issue_id)
        return (
          <li key={step.issue_id} className="flex flex-wrap items-center gap-2">
            <span className="min-w-0">{step.label} <span className="text-xs">(issue ID {step.issue_id})</span></span>
            {canonicalIssueId != null && (
              <span data-testid="plan-recovery-issue-actions">
                <CompactIssueCardTrigger
                  issueId={canonicalIssueId}
                  threadTitle={title}
                  issueNumber={number}
                  card={cardsByIssue.get(canonicalIssueId) ?? null}
                  hideTitle
                />
              </span>
            )}
          </li>
        )
      })}
    </ul>
  )
}

export function CandidateChanges({
  candidate,
  cardsByIssue,
  showFullOrder,
  onToggleFullOrder,
}: {
  candidate: RecoveryCandidate
  cardsByIssue: Map<number, IssueCard>
  showFullOrder: boolean
  onToggleFullOrder: (open: boolean) => void
}) {
  return (
    <div className="mt-3 space-y-3 text-sm" data-testid="plan-recovery-diff">
      <p className="font-semibold text-[var(--theme-text-primary)]">
        Preview: {candidate.steps.length} entries, {candidate.mode} mode
      </p>
      {candidate.added_steps.length > 0 && (
        <div>
          <p>Newly authoritative issues ({candidate.added_steps.length}):</p>
          <StepNames steps={candidate.added_steps} cardsByIssue={cardsByIssue} />
        </div>
      )}
      {candidate.removed_steps.length > 0 && (
        <div>
          <p>Saved Plan issues absent from this list ({candidate.removed_steps.length}):</p>
          <StepNames steps={candidate.removed_steps} cardsByIssue={cardsByIssue} />
        </div>
      )}
      {candidate.order_changed && (
        <p className="font-semibold text-[var(--theme-warning)]">
          This selection changes the relative reading order of existing issues.
        </p>
      )}
      {candidate.added_steps.length === 0 &&
        candidate.removed_steps.length === 0 &&
        !candidate.order_changed && (
          <p>The saved membership and order match this Reading List.</p>
        )}
      <details
        open={showFullOrder}
        onToggle={(event) => onToggleFullOrder(event.currentTarget.open)}
      >
        <summary className="cursor-pointer font-semibold">View the complete proposed reading order</summary>
        <StepNames steps={candidate.steps} cardsByIssue={cardsByIssue} />
      </details>
    </div>
  )
}


/** The shared relink mutation both recovery flows drive and report on. */
export type RelinkMutation = ReturnType<typeof useRelinkReadingPlan>

/** A stale optimistic token or a rejected write is never a silent no-op. */
export function RelinkFailure({ apply, onRefresh }: { apply: RelinkMutation; onRefresh: () => void }) {
  if (!apply.isError) return null
  return (
    <p role="alert" className="text-sm text-[var(--theme-error)]">
      {apply.error?.message ?? 'The relink failed'}. Refresh the preview before retrying.
      <button
        type="button"
        className="ml-2 underline"
        onClick={onRefresh}
      >Refresh preview</button>
    </p>
  )
}

/** One candidate authority. Linked lists are marked so the loss is never a surprise. */
function AuthorityOption({
  candidate,
  isLinked,
  checked,
  onSelect,
}: {
  candidate: RecoveryCandidate
  isLinked: boolean
  checked: boolean
  onSelect: (listId: number) => void
}) {
  return (
    <label className="flex cursor-pointer items-start gap-3 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3">
      <input
        type="radio"
        name="plan-recovery-authority"
        className="mt-1"
        value={candidate.list_id}
        checked={checked}
        onChange={() => onSelect(candidate.list_id)}
      />
      <span className="min-w-0 space-y-1">
        <span className="flex flex-wrap items-center gap-2 font-semibold">
          {candidate.name} <span className="text-xs">(list #{candidate.list_id})</span>
          {isLinked && (
            <span className="rounded-full border border-[var(--theme-continuity-accent)] px-2 py-0.5 text-[11px] font-semibold text-[var(--theme-continuity-accent)]">
              Currently linked
            </span>
          )}
        </span>
        <span className="block text-xs text-[var(--theme-text-muted)]">
          {candidate.steps.length} entries · {candidate.mode} mode · updated {candidate.list_updated_at}
        </span>
      </span>
    </label>
  )
}

/**
 * A Plan whose authority is ambiguous (more than one linked list, #6428) or
 * whose single authority the reader deliberately wants to replace (#6625).
 * Every linked authority is listed, the chosen list's added, removed and
 * reordered steps are previewed, and the optimistic tokens only move after
 * confirmation. The losing authorities are retired to history by the server.
 */
export function AuthorityPlanRecovery({
  preview,
  variant,
  selectedId,
  onSelect,
  acknowledged,
  onAcknowledge,
  cardsByIssue,
  showFullOrder,
  onToggleFullOrder,
  apply,
  onRefresh,
}: {
  preview: PlanRecoveryPreview
  variant: 'ambiguous' | 'linked'
  selectedId: number | null
  onSelect: (listId: number | null) => void
  acknowledged: boolean
  onAcknowledge: (acknowledged: boolean) => void
  cardsByIssue: Map<number, IssueCard>
  showFullOrder: boolean
  onToggleFullOrder: (open: boolean) => void
  apply: RelinkMutation
  onRefresh: () => void
}) {
  const replacingSingleAuthority = variant === 'linked'
  // After a deliberate relink, the old authority is the list the reader came
  // from to delete. Remember it only for the confirmed write, so a selection
  // change or cancel never turns into a navigation offer.
  const [returnListId, setReturnListId] = useState<number | null>(null)
  const linkedIds = new Set(preview.linked_lists.map((list) => list.list_id))
  const candidateIds = new Set(preview.candidates.map((candidate) => candidate.list_id))
  const linkedOptions = preview.candidates.filter((candidate) => linkedIds.has(candidate.list_id))
  const otherOptions = preview.candidates.filter((candidate) => !linkedIds.has(candidate.list_id))
  // A linked authority whose entries the preview could not read (for example a
  // list deleted between the two preview reads) is named but never selectable:
  // relinking needs its steps and its optimistic token.
  const unresolvedAuthorities: LinkedList[] = preview.linked_lists.filter(
    (list) => !candidateIds.has(list.list_id),
  )
  const selected = preview.candidates.find((candidate) => candidate.list_id === selectedId) ?? null
  // Everything still linked that is not the choice loses authority on confirm.
  const retiredAuthorities: LinkedList[] = selected
    ? preview.linked_lists.filter((list) => list.list_id !== selected.list_id)
    : []
  const currentAuthority = preview.linked_lists[0] ?? null

  return (
    <section
      className="mt-4 space-y-4 rounded-xl border border-[var(--theme-warning)] p-4 text-[var(--theme-text-primary)]"
      aria-label={replacingSingleAuthority ? 'Change the Reading Plan source' : 'Choose a Reading Plan source'}
      data-testid={replacingSingleAuthority ? 'linked-plan-recovery' : 'ambiguous-plan-recovery'}
    >
      <h2 className="text-lg font-bold">
        {replacingSingleAuthority
          ? "Change this Plan's reading-order source"
          : "Choose this Plan's reading-order source"}
      </h2>
      <p>
        {replacingSingleAuthority ? (
          <>
            This Plan currently follows <strong>{currentAuthority?.name}</strong>{' '}
            (Reading List <strong>#{currentAuthority?.list_id}</strong>). Choose a different owned
            Reading List to make authoritative. Only that link changes, and nothing changes until
            you confirm.
          </>
        ) : (
          <>
            More than one Reading List claims authority over <strong>{preview.plan_name}</strong>,
            so no single source can be assumed. Choose the one list whose issues and order this
            Plan must follow. Nothing changes until you confirm.
          </>
        )}
      </p>

      {!replacingSingleAuthority && (
        <div>
          <h3 className="text-sm font-semibold">
            Surviving Plan references ({preview.retained_steps.length})
          </h3>
          {preview.retained_steps.length > 0 ? (
            <StepNames steps={preview.retained_steps} cardsByIssue={cardsByIssue} />
          ) : (
            <p className="text-sm text-[var(--theme-text-muted)]">
              This Plan has no surviving issue references.
            </p>
          )}
        </div>
      )}

      <fieldset className="space-y-2">
        <legend className="text-sm font-semibold">
          {replacingSingleAuthority ? 'Replace the authoritative Reading List' : 'Authoritative Reading List'}
        </legend>
        {replacingSingleAuthority
          ? linkedOptions.map((candidate) => (
              <div
                key={candidate.list_id}
                className="rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3"
                data-testid="current-plan-authority"
              >
                <p className="font-semibold">
                  {candidate.name} <span className="text-xs">(list #{candidate.list_id})</span>
                </p>
                <p className="text-xs text-[var(--theme-text-muted)]">
                  Current authority · {candidate.steps.length} entries · {candidate.mode} mode
                </p>
              </div>
            ))
          : (
            <>
              {linkedOptions.length > 0 && (
                <p className="text-xs text-[var(--theme-text-muted)]">
                  Currently linked authorities ({linkedOptions.length})
                </p>
              )}
              {linkedOptions.map((candidate) => (
                <AuthorityOption
                  key={candidate.list_id}
                  candidate={candidate}
                  isLinked
                  checked={selectedId === candidate.list_id}
                  onSelect={onSelect}
                />
              ))}
            </>
          )}
        {unresolvedAuthorities.map((list) => (
          <p key={list.list_id} className="text-xs text-[var(--theme-text-muted)]">
            {list.name} is linked, but its current entries are unavailable, so it cannot be
            chosen. (Reading List #{list.list_id})
          </p>
        ))}
        {otherOptions.length > 0 && (
          <p className="text-xs text-[var(--theme-text-muted)]">
            Other owned Reading Lists ({otherOptions.length})
          </p>
        )}
        {otherOptions.map((candidate) => (
          <AuthorityOption
            key={candidate.list_id}
            candidate={candidate}
            isLinked={false}
            checked={selectedId === candidate.list_id}
            onSelect={onSelect}
          />
        ))}
      </fieldset>

      {selected && !(replacingSingleAuthority && linkedIds.has(selected.list_id)) && (
        <>
          {replacingSingleAuthority && currentAuthority && (
            <p className="text-sm" data-testid="authority-change-summary">
              Current authority: <strong>#{currentAuthority.list_id}</strong>{' '}
              {currentAuthority.name} → New authority: <strong>#{selected.list_id}</strong>{' '}
              {selected.name}
            </p>
          )}
          <CandidateChanges
            candidate={selected}
            cardsByIssue={cardsByIssue}
            showFullOrder={showFullOrder}
            onToggleFullOrder={onToggleFullOrder}
          />
          {retiredAuthorities.length > 0 && (
            <p className="text-sm">
              Confirming makes {selected.name} the only authority. The other linked{' '}
              {retiredAuthorities.length === 1 ? 'list' : 'lists'} stay as history and no longer
              drive this Plan: {retiredAuthorities.map((list) => list.name).join(', ')}.
            </p>
          )}
          <label className="flex items-start gap-3">
            <input
              type="checkbox"
              className="mt-1"
              checked={acknowledged}
              onChange={(event) => onAcknowledge(event.target.checked)}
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
            onClick={() => {
              if (replacingSingleAuthority && currentAuthority) {
                setReturnListId(currentAuthority.list_id)
              }
              void apply.mutate({
                list_id: selected.list_id,
                expected_plan_updated_at: preview.plan_updated_at,
                expected_list_updated_at: selected.list_updated_at,
                confirm: true,
              })
            }}
          >
            {apply.isPending ? 'Relinking…' : `Relink to ${selected.name}`}
          </button>
          <RelinkFailure apply={apply} onRefresh={onRefresh} />
        </>
      )}
      {/* The refetched preview makes the chosen list the current authority, so
          the no-op relink above hides while this return path stays (#6625). */}
      {apply.isSuccess && returnListId != null && (
        <p className="text-sm" data-testid="relink-return-to-delete">
          <Link className="underline" to={`/reading-lists/${returnListId}`}>
            Return to Reading List #{returnListId}
          </Link>{' '}
          to delete it now that it is no longer authoritative.
        </p>
      )}
    </section>
  )
}
