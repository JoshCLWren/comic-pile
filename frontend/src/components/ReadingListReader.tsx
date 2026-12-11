import { useQuery } from '@tanstack/react-query'
import { ReadingGraphProblemCard } from './ReadingGraphProblemCard'
import { Link } from 'react-router-dom'
import { customCBLApi } from '../services/api-custom-cbl'
import { globalCblApi } from '../services/api-global-cbl'
import { queryKeys } from '../query/queryKeys'
import { EligibilityExplanation } from './EligibilityExplanation'
import { ReaderIssueActions } from './ReaderIssueActions'
import { CblReadingListFinder } from './CblSourceFinder'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'
import { RecoveryActionLinks } from './RecoveryActionLinks'
import { readingRecoveryLinks } from '../utils/recoveryActions'
import { AuthoredOrderExplanation } from './AuthoredOrderExplanation'
import { threadIssueRoutePath } from '../utils/threadRoutes'
import { ReadingListCoverStrip } from './readingLists/ReadingListCoverStrip'
import { ReadingListHero } from './readingLists/ReadingListHero'
import { SharedDefinitionAuthoredOrder } from './SharedDefinitionAuthoredOrder'

const AVAILABILITY = {
  read: 'Read', available: 'Available now', blocked: 'Waiting', later: 'After earlier unread issues in this series',
  excluded: 'Excluded from your collection', inactive: 'Series is inactive', legacy: 'Open series for current availability',
}

function availabilityLabel(availability: string): string {
  // SAFETY: the v2 reader endpoint only emits the seven AVAILABILITY keys, but the regenerated OpenAPI
  // schema types availability as plain string, so indexing needs this narrowing assertion. An unexpected
  // value falls back to the raw string instead of rendering undefined.
  return AVAILABILITY[availability as keyof typeof AVAILABILITY] ?? availability
}

/** Current authored membership, never the shorter historical plan copy. */
export function ReadingListReader({
  listId,
  backTo,
  recoveryEnabled = true,
}: {
  listId: number
  backTo?: string
  /** The retiring Plan UI must not gain new recovery affordances (#4657/#3678). */
  recoveryEnabled?: boolean
}) {
  const query = useQuery({
    queryKey: queryKeys.customCBLs.reader(listId),
    queryFn: () => customCBLApi.getReader(listId),
  })
  const entries = query.data?.entries ?? []
  // One bounded batch for every visible entry — never one request per row.
  const issueCards = useIssueCards(
    entries.flatMap((entry) => [
      entry.issue_id,
      ...(entry.explanation?.blocking_dependencies ?? []).flatMap((dependency) =>
        dependency.issue_id != null ? [dependency.issue_id] : [],
      ),
    ]),
    { enabled: query.isSuccess },
  )
  const defsQuery = useQuery({
    queryKey: queryKeys.globalCblDefinitions.list(null),
    queryFn: () => globalCblApi.list({ page_size: 50 }),
    enabled: query.isSuccess,
  })
  const matchedDef = (defsQuery.data?.definitions ?? []).find((d) => d.my_custom_cbl_list_id === listId) ?? null
  const defDetailQuery = useQuery({
    queryKey: queryKeys.globalCblDefinitions.detail(matchedDef?.id ?? -1),
    queryFn: () => {
      // The id comes from the same list lookup that populates the query key; the
      // explicit guard makes the disabled/sentinel case fail instead of fetching
      // the sentinel id if the key and enabled logic ever drift apart.
      if (matchedDef == null) throw new Error('No shared definition matches this Reading List.')
      return globalCblApi.get(matchedDef.id)
    },
    enabled: matchedDef != null,
  })
  const sharedDef = defDetailQuery.data
  if (query.isPending) return <p>Loading Reading List…</p>
  if (query.isError) return <div role="alert"><p>Unable to load this Reading List.</p><button type="button" onClick={() => void query.refetch()}>Retry list</button></div>
  const view = query.data
  const cardsByIssue = indexIssueCards(issueCards.data)
  const available = entries.filter(
    (entry) => entry.availability === 'available' && entry.status !== 'read' && !entry.skipped,
  )
  const firstActionable =
    available[0] ?? entries.find((entry) => entry.availability === 'blocked' && !entry.skipped)
  const nextRequired = view.mode === 'strict' ? available[0] : null
  const stepLabel = (entry: (typeof entries)[number]): string => {
    if (entry.status === 'read') return 'Completed'
    if (entry.skipped) return 'Skipped in this list'
    if (entry === nextRequired) return 'Next required'
    if (entry.availability === 'blocked') return 'Waiting'
    if (entry.availability === 'available') return 'Eligible'
    return 'See details'
  }
  return <section aria-label={`Read ${view.name}`} className="space-y-3">
    <ReadingGraphProblemCard />
    <ReadingListHero view={view} cardsByIssue={cardsByIssue} />
    {sharedDef && (
      <section className="surface-panel rounded-xl p-3 space-y-2" aria-label="Shared definition details" data-testid="reading-list-shared-definition">
        <p className="text-xs font-bold uppercase tracking-[0.18em] text-[var(--theme-text-muted)]">Shared definition</p>
        <p className="text-sm text-[var(--theme-text-primary)]">
          Mode: <span className="font-semibold">{sharedDef.mode}</span> · Authored entries: {sharedDef.entry_count}
        </p>
        <p className="text-sm text-[var(--theme-text-muted)]">
          Checkpoints: {sharedDef.entries.filter((e) => e.is_checkpoint).length} · Gated entries: {sharedDef.entries.filter((e) => e.gate !== 'none').length}
        </p>
        <SharedDefinitionAuthoredOrder definition={sharedDef} />
        {sharedDef.my_unresolved_references.length > 0 && (
          <div>
            <p className="text-sm font-semibold text-[var(--theme-warning)]">Your unresolved entries</p>
            <ul className="mt-1 list-disc pl-5 text-sm text-[var(--theme-text-muted)]">
              {sharedDef.my_unresolved_references.map((ref) => (
                <li key={ref.id}>
                  #{ref.position} {ref.series_name ?? 'Unknown series'} {ref.issue_number ?? ''} (unmapped for you)
                </li>
              ))}
            </ul>
          </div>
        )}
        {sharedDef.my_unresolved_references.length === 0 && (
          <p className="text-sm text-[var(--theme-text-muted)]">All authored entries are mapped for your collection.</p>
        )}
      </section>
    )}
    {issueCards.isError && (
      <div role="alert" className="rounded-xl border border-[var(--theme-danger)] bg-[var(--theme-bg-panel)] p-3 text-[var(--theme-danger)]">
        <p>Unable to load issue cards.</p>
        <button type="button" onClick={() => void issueCards.refetch()} className="mt-2 min-h-11 rounded-lg px-3 text-sm font-bold text-[var(--theme-primary-action)] hover:underline">
          Retry cards
        </button>
      </div>
    )}
    <CblReadingListFinder
      listId={listId}
      listName={view.name}
      backTo={backTo ?? '/continuity-plans'}
      backLabel="Reading Plans"
      testIdPrefix="cbl-reading-list"
    />
    {recoveryEnabled && available.length === 0 && firstActionable && (
      <div className="surface-panel rounded-xl p-3" data-testid="reading-list-first-actionable">
        <p className="text-sm font-bold text-[var(--theme-text-primary)]">
          Nothing available right now. Start here:{' '}
          <Link
            to={threadIssueRoutePath(firstActionable.thread_id, firstActionable.issue_id)}
            className="text-[var(--theme-continuity-accent)] underline"
          >
            {firstActionable.series_name} #{firstActionable.issue_number}
          </Link>
        </p>
        <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
          {firstActionable.explanation?.blocking_reasons?.[0] ?? availabilityLabel(firstActionable.availability)}
        </p>
        <RecoveryActionLinks links={readingRecoveryLinks({
          listId,
          threadId: firstActionable.thread_id,
          issueId: firstActionable.issue_id,
          authoredIssueNumber: firstActionable.issue_number,
          mappingState: cardsByIssue.get(firstActionable.issue_id)?.mapping_state,
          hasConfirmedIdentity: cardsByIssue.get(firstActionable.issue_id)?.has_confirmed_identity,
          issueNumberAlias: cardsByIssue.get(firstActionable.issue_id)?.issue_number_alias,
          providerIssueNumber: cardsByIssue.get(firstActionable.issue_id)?.provider_issue_number,
          reasons: firstActionable.explanation?.blocking_reasons,
          blockers: firstActionable.explanation?.blocking_dependencies?.map((dependency) => ({
            label: dependency.label,
            threadId: dependency.thread_id,
            issueId: dependency.issue_id,
            listId: dependency.list_id,
          })),
        })} />
      </div>
    )}
    {recoveryEnabled && (
      <AuthoredOrderExplanation
        entries={entries.map((entry) => ({
          issue_id: entry.issue_id,
          issue_number: entry.issue_number,
          thread_id: entry.thread_id,
          series_name: entry.series_name,
          position: entry.position,
          provider_issue_number: cardsByIssue.get(entry.issue_id)?.provider_issue_number,
          issue_number_alias: cardsByIssue.get(entry.issue_id)?.issue_number_alias,
        }))}
        listId={listId}
      />
    )}
    {(view.entries ?? []).length === 0 ? null : <ol className="space-y-2">
      {(view.entries ?? []).map((entry) => <li key={entry.issue_id} data-testid="reading-list-reader-entry" className="surface-panel rounded-xl p-3">
        <div className="flex flex-wrap items-start gap-3">
          <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-[var(--theme-border)] text-xs font-black text-[var(--theme-text-muted)]" aria-label={`Position ${entry.position}`}>
            {entry.position}
          </span>
          <ReadingListCoverStrip
            issueIds={[entry.issue_id]}
            cardsByIssue={cardsByIssue}
            label={`Cover for ${entry.series_name} #${entry.issue_number}`}
            altPrefix="Sequence cover for"
            max={1}
          />
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <Link to={`/thread/${entry.thread_id}`} className="text-sm font-semibold text-[var(--theme-text-primary)]">{entry.series_name} #{entry.issue_number}</Link>
              <span className={`rounded-full border px-2 py-0.5 text-[11px] font-bold ${
                entry === nextRequired
                  ? 'border-[var(--theme-continuity-accent)] text-[var(--theme-continuity-accent)]'
                  : 'border-[var(--theme-border)] text-[var(--theme-text-muted)]'
              }`}>
                {stepLabel(entry)}
              </span>
            </div>
          </div>
        </div>
        {entry.skipped && <p className="mt-2 text-xs text-[var(--theme-text-muted)]">Skipped only in this list; other lists and Roll may still offer it.</p>}
        <EligibilityExplanation isBlocked={entry.availability === 'blocked'} emptyLabel={availabilityLabel(entry.availability)} reasons={entry.explanation?.blocking_reasons} dependencies={entry.explanation?.blocking_dependencies} cardsByIssue={cardsByIssue} />
        {recoveryEnabled && (
          <RecoveryActionLinks links={readingRecoveryLinks({
            listId,
            threadId: entry.thread_id,
            issueId: entry.issue_id,
            authoredIssueNumber: entry.issue_number,
            mappingState: cardsByIssue.get(entry.issue_id)?.mapping_state,
            hasConfirmedIdentity: cardsByIssue.get(entry.issue_id)?.has_confirmed_identity,
            issueNumberAlias: cardsByIssue.get(entry.issue_id)?.issue_number_alias,
            providerIssueNumber: cardsByIssue.get(entry.issue_id)?.provider_issue_number,
            reasons: entry.explanation?.blocking_reasons,
            blockers: entry.explanation?.blocking_dependencies?.map((dependency) => ({
              label: dependency.label,
              threadId: dependency.thread_id,
              issueId: dependency.issue_id,
              listId: dependency.list_id,
            })),
          })} />
        )}
        <ReaderIssueActions issueId={entry.issue_id} threadId={entry.thread_id} issueNumber={entry.issue_number} isRead={entry.status === 'read'} available={entry.availability === 'available'} availability={entry.availability} seriesTitle={entry.series_name} card={cardsByIssue.get(entry.issue_id)} />
      </li>)}
    </ol>}
  </section>
}
