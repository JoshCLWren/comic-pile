import TriStateCheckbox from '../../components/TriStateCheckbox'
import CompactIssueCardTrigger from '../../components/CompactIssueCardTrigger'
import type { CBLAdoptionPreviewEntry } from '../../services/api-cbl-sources'
import type { IssueCard } from '../../services/issueCardsApi'
import { cblEntryCheckboxLabel, type CblSeriesGroup } from '../../utils/cblAdoptionPlan'
import { identityResolutionReason } from '../../utils/cblResolutionReason'
import { groupSelectionLabel, statusClass, statusLabel } from './browseHelpers'

interface CblSourceChecklistProps {
  seriesGroups: CblSeriesGroup[]
  expandedGroups: Record<string, boolean>
  ownedCardsByIssue: Map<number, IssueCard>
  isCommitting: boolean
  onChooseAllSeries: (include: boolean) => void
  onChooseSeriesGroup: (group: CblSeriesGroup, include: boolean) => void
  onToggleGroup: (groupId: string) => void
  onChooseEntry: (entry: CBLAdoptionPreviewEntry, include: boolean) => void
}

/**
 * The Customize checklist: one row per Comic Vine volume with a tri-state
 * checkbox, and the volume's issues when the reader expands it.
 */
export function CblSourceChecklist({
  seriesGroups,
  expandedGroups,
  ownedCardsByIssue,
  isCommitting,
  onChooseAllSeries,
  onChooseSeriesGroup,
  onToggleGroup,
  onChooseEntry,
}: CblSourceChecklistProps) {
  return (
    <div className="space-y-3 border-t border-[var(--theme-border)] pt-4">
      <section className="space-y-2" aria-labelledby="cbl-checklist-heading">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3
            id="cbl-checklist-heading"
            className="text-sm font-bold text-[var(--theme-text-primary)]"
          >
            Included issues
          </h3>
          <div className="flex gap-2">
            <button
              type="button"
              disabled={isCommitting}
              onClick={() => onChooseAllSeries(true)}
              className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
            >
              Include all
            </button>
            <button
              type="button"
              disabled={isCommitting}
              onClick={() => onChooseAllSeries(false)}
              className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-muted)] disabled:opacity-50"
            >
              Include none
            </button>
          </div>
        </div>
        <ul
          className="max-h-[28rem] space-y-2 overflow-y-auto pr-1"
          aria-label="Source checklist"
        >
          {seriesGroups.map((group) => {
            const expanded = Boolean(expandedGroups[group.id])
            return (
              <li
                key={group.id}
                className="rounded-lg border border-[var(--theme-border)]"
              >
                <div className="flex flex-wrap items-center gap-2 p-2">
                  <TriStateCheckbox
                    checked={group.state === 'checked'}
                    indeterminate={group.state === 'indeterminate'}
                    disabled={isCommitting}
                    label={`Include ${group.label} series`}
                    onChange={(include) => onChooseSeriesGroup(group, include)}
                  />
                  <span className="min-w-0 flex-1 truncate text-sm font-bold text-[var(--theme-text-primary)]">
                    {group.label}
                  </span>
                  <span className="shrink-0 text-xs text-[var(--theme-text-muted)]">
                    {groupSelectionLabel(group)}
                  </span>
                  <button
                    type="button"
                    disabled={isCommitting}
                    aria-expanded={expanded}
                    aria-label={`${expanded ? 'Hide' : 'Show'} issues for ${group.label}`}
                    onClick={() => onToggleGroup(group.id)}
                    className="min-h-9 shrink-0 rounded-lg border border-[var(--theme-border)] px-2 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                  >
                    {expanded ? 'Hide issues' : 'Show issues'}
                  </button>
                </div>
                {expanded && (
                  <ul className="space-y-1 border-t border-[var(--theme-border)] p-2">
                    {group.entries.map((entry) => {
                      const comicName = `${entry.series_name} #${entry.issue_number}`
                      const resolutionReason = identityResolutionReason(entry)
                      const canReviewExclusion =
                        entry.adoption_class === 'ambiguous_unresolved' ||
                        entry.collection_exclusion_reason === 'collection_identity_requires_review'
                      return (
                        <li
                          key={entry.cbl_entry_id}
                          className="flex gap-3 rounded-lg border border-[var(--theme-border)] px-3 py-2 text-sm"
                        >
                          <span className="w-7 shrink-0 text-right font-mono text-xs text-[var(--theme-text-dim)]">
                            {entry.cbl_position}
                          </span>
                          <span className="min-w-0 flex-1">
                            <span className="block truncate font-bold text-[var(--theme-text-primary)]">
                              {comicName}
                            </span>
                            <span className={`block text-xs ${statusClass(entry)}`}>
                              {statusLabel(entry)}
                            </span>
                            {resolutionReason && (
                              <span className="mt-1 block text-xs text-[var(--theme-warning)]">
                                {resolutionReason}
                              </span>
                            )}
                            {entry.adoption_class === 'existing' && entry.resolved_issue_id != null && (
                              <div className="mt-1">
                                <CompactIssueCardTrigger
                                  issueId={entry.resolved_issue_id}
                                  threadTitle={entry.series_name}
                                  issueNumber={entry.issue_number}
                                  status={entry.read_status === 'read' ? 'read' : 'unread'}
                                  card={ownedCardsByIssue.get(entry.resolved_issue_id) ?? null}
                                  hideTitle
                                />
                              </div>
                            )}
                          </span>
                          {!canReviewExclusion && (
                            <label className="flex shrink-0 items-center gap-2 text-xs font-bold text-[var(--theme-text-primary)]">
                              <input
                                type="checkbox"
                                checked={entry.adopted}
                                disabled={isCommitting}
                                aria-label={cblEntryCheckboxLabel(group, entry)}
                                onChange={(event) =>
                                  onChooseEntry(entry, event.target.checked)
                                }
                              />
                              Include
                            </label>
                          )}
                          {canReviewExclusion && (
                            <button
                              type="button"
                              disabled={isCommitting}
                              onClick={() =>
                                onChooseEntry(entry, entry.adoption_decision === 'excluded')
                              }
                              className="min-h-9 shrink-0 rounded-lg border border-[var(--theme-border)] px-2 text-xs font-bold text-[var(--theme-text-muted)] disabled:opacity-50"
                            >
                              {entry.adoption_decision === 'excluded' ? 'Unskip' : 'Skip'}
                            </button>
                          )}
                        </li>
                      )
                    })}
                  </ul>
                )}
              </li>
            )
          })}
        </ul>
        <p className="text-xs text-[var(--theme-text-dim)]">
          Every issue starts checked. Uncheck a volume to leave all of its issues out, or
          show its issues to change them one at a time; a partly selected volume shows the
          mixed state. Comics stay in ComicPile.
        </p>
      </section>
    </div>
  )
}
