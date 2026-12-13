import { useId, useLayoutEffect, useRef, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { useSavedReadingList } from '../utils/readingListPosition'
import { useSharedList } from './readingLists/sharedDefinitionQueries'
import { SharedOrder } from './readingLists/SharedEditor'
import { ReadingGraphProblemCard } from './ReadingGraphProblemCard'
import { Link } from 'react-router-dom'
import { customCBLApi } from '../services/api-custom-cbl'
import { queryKeys } from '../query/queryKeys'
import { EligibilityExplanation } from './EligibilityExplanation'
import { ReaderIssueActions } from './ReaderIssueActions'
import { CblReadingListFinder } from './CblSourceFinder'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'
import { RecoveryActionLinks } from './RecoveryActionLinks'
import StopReadingAction from './StopReadingAction'
import { readingRecoveryLinks } from '../utils/recoveryActions'
import { AuthoredOrderExplanation } from './AuthoredOrderExplanation'
import { threadIssueRoutePath } from '../utils/threadRoutes'
import { ReadingListCoverStrip } from './readingLists/ReadingListCoverStrip'
import { ReadingListHero } from './readingLists/ReadingListHero'
import { ReadingListTransitMap, type TransitViewport } from './readingLists/ReadingListTransitMap'
import { readAppScrollOffset } from '../scroll/appScrollElement'
import { restoreRouteScrollPosition } from '../scroll/scrollCoordinator'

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
  showSharedOrder = true,
}: {
  listId: number
  backTo?: string
  /** The retiring Plan UI must not gain new recovery affordances (#4657/#3678). */
  recoveryEnabled?: boolean
  showSharedOrder?: boolean
}) {
  const shared = useSharedList(showSharedOrder ? listId : null)
  const participation = useQuery({ queryKey: queryKeys.customCBLs.detail(listId), queryFn: () => customCBLApi.get(listId), enabled: Boolean(shared.summary) })
  const query = useSavedReadingList(listId)
  const allEntries = query.data?.entries ?? []
  // Skipped entries are omitted from the displayed sequence, the route/map and
  // the counts. They remain in the saved list with their order, history and ratings.
  const skippedCount = allEntries.reduce((count, entry) => count + (entry.skipped ? 1 : 0), 0)
  const skippedUnreadCount = allEntries.reduce(
    (count, entry) => count + (entry.skipped && entry.status !== 'read' ? 1 : 0),
    0,
  )
  const entries = allEntries.filter((entry) => !entry.skipped)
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
  const [saved] = useState(() => {
    // SAFETY: `transit` is only ever written by this reader's own remember() below through
    // history.replaceState with a ReaderSnapshot, and the next line rejects any snapshot whose
    // listId is not this list before its fields are trusted.
    const snapshot = window.history.state?.transit as ReaderSnapshot | undefined
    return snapshot?.listId === listId ? snapshot : undefined
  })
  const [selectedIssueId, setSelectedIssueId] = useState(saved?.issueId ?? null)
  const [mapOpen, setMapOpen] = useState(saved?.mapOpen ?? false)
  const [viewport, setViewport] = useState<TransitViewport>(saved?.viewport ?? { full: false, anchor: null })
  function selectIssue(issueId: number) {
    setSelectedIssueId(issueId)
    setViewport({ full: viewport.full, anchor: null })
  }
  const mapPanelId = useId()
  const reader = useRef<HTMLElement>(null)
  const restored = useRef(false)
  const selectedEntry = entries.find((entry) => entry.issue_id === selectedIssueId) ??
    entries.find((entry) => entry.availability === 'available' && entry.status !== 'read' && !entry.skipped) ??
    entries.find((entry) => entry.availability === 'blocked' && !entry.skipped) ?? entries[0]
  const selectedKey = selectedEntry?.issue_id ?? null

  useLayoutEffect(() => {
    const root = reader.current
    if (!root || selectedKey == null || new URLSearchParams(location.search).get('view') !== 'reader') return
    const key = history.state?.key
    if (saved && !restored.current) {
      restored.current = true
      const target = Array.from(root.querySelectorAll<HTMLElement>('[data-reader-focus]'))
        .find((element) => element.dataset.readerFocus === saved.focus)
      target?.focus({ preventScroll: true })
      restoreRouteScrollPosition(saved.y)
    }
    // Keep the router's key/index and user state intact. A POP can switch the
    // history entry before React unmounts this reader.
    function remember() {
      if (history.state?.key !== key) return
      const focus = document.activeElement instanceof HTMLElement ? document.activeElement.dataset.readerFocus : undefined
      const transit: ReaderSnapshot = {
        listId, issueId: selectedKey, mapOpen, viewport, y: readAppScrollOffset(),
        focus: focus ?? history.state?.transit?.focus,
      }
      history.replaceState({ ...history.state, transit }, '')
    }
    remember()
    root.addEventListener('focusin', remember)
    window.addEventListener('scroll', remember)
    return () => {
      root.removeEventListener('focusin', remember)
      window.removeEventListener('scroll', remember)
    }
  }, [listId, saved, selectedKey, mapOpen, viewport])
  if (query.isPending) return <p>Loading Reading List…</p>
  if (query.isError) return <div role="alert"><p>Unable to load this Reading List.</p><button type="button" onClick={() => void query.refetch()}>Retry list</button></div>
  const view = { ...query.data, entries }
  const cardsByIssue = indexIssueCards(issueCards.data)
  const available = entries.filter(
    (entry) => entry.availability === 'available' && entry.status !== 'read' && !entry.skipped,
  )
  const firstActionable =
    available[0] ?? entries.find((entry) => entry.availability === 'blocked' && !entry.skipped)
  const nextRequired = view.mode === 'strict' ? available[0] : null
  const selectedDependencyLabels = new Set(
    (selectedEntry?.explanation?.blocking_dependencies ?? []).map((dependency) => dependency.label),
  )
  const selectedBlockers = [
    ...(selectedEntry?.explanation?.blocking_dependencies ?? []).map((dependency) => dependency.label),
    ...(selectedEntry?.explanation?.blocking_reasons ?? []).filter(
      (reason) => !selectedDependencyLabels.has(reason),
    ),
  ]
  const stepLabel = (entry: (typeof entries)[number]): string => {
    if (entry.status === 'read') return 'Completed'
    if (entry === nextRequired) return 'Next required'
    if (entry.availability === 'blocked') return 'Waiting'
    if (entry.availability === 'available') return 'Eligible'
    return 'See details'
  }
  return <section ref={reader} aria-label={`Read ${view.name}`} className="space-y-3">
    <ReadingGraphProblemCard />
    <ReadingListHero view={view} cardsByIssue={cardsByIssue} totalEntryCount={allEntries.length} skippedUnreadCount={skippedUnreadCount} />
    {shared.definition && participation.data && <SharedOrder definition={shared.definition} list={participation.data} />}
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
    {recoveryEnabled && (
      <section
        aria-label="Stop reading this list"
        className="surface-panel rounded-xl p-3"
        data-testid="reading-list-stop-reading"
      >
        <p className="text-sm font-bold text-[var(--theme-text-primary)]">Stop reading</p>
        <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
          Abandon the rest of this list, or everything from the selected issue onward.
          Stopping one series keeps the others in order — use its card for that.
        </p>
        <div className="mt-2 flex flex-wrap gap-2">
          <StopReadingAction intent="whole_list" listId={listId} listName={view.name} />
          {selectedEntry && (
            <StopReadingAction
              intent="branch"
              listId={listId}
              listName={view.name}
              anchorIssueId={selectedEntry.issue_id}
              anchorLabel={`${selectedEntry.series_name} #${selectedEntry.issue_number}`}
            />
          )}
        </div>
      </section>
    )}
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
    {entries.length === 0 ? (
      allEntries.length > 0 ? (
        <div className="surface-panel rounded-xl p-4" data-testid="reading-list-all-skipped">
          <p className="text-sm font-bold text-[var(--theme-text-primary)]">Every entry in this list is skipped.</p>
          <p className="mt-1 text-sm text-[var(--theme-text-muted)]">Skipped entries keep their saved order, reading history and ratings. Restore them from the list editor to keep reading.</p>
          <Link to={`/reading-lists/${listId}`} className="mt-3 inline-flex min-h-11 items-center text-sm font-bold text-[var(--theme-continuity-accent)] underline">
            Manage skipped issues in the list editor
          </Link>
        </div>
      ) : null
    ) : (
      <div className="space-y-3">
        {skippedCount > 0 && (
          <p className="text-xs text-[var(--theme-text-muted)]" data-testid="reading-list-skipped-note">
            {skippedCount} skipped {skippedCount === 1 ? 'entry is' : 'entries are'} hidden. Skipping is list-local: those issues keep their saved order, reading history and ratings, stay in your collection and in other lists.{' '}
            <Link to={`/reading-lists/${listId}`} className="font-semibold text-[var(--theme-continuity-accent)] underline">Manage skipped issues</Link>
          </p>
        )}
        <div className="grid min-w-0 gap-3 lg:grid-cols-2 lg:items-start">
          <ol className="min-w-0 space-y-2">
            {entries.map((entry) => {
              const selected = entry.issue_id === selectedKey
              return <li key={entry.issue_id} data-testid="reading-list-reader-entry" data-selected={selected ? 'true' : undefined} className={`surface-panel rounded-xl p-3 ${selected ? 'ring-1 ring-[var(--theme-continuity-accent)]' : ''}`}>
                <div className="flex flex-wrap items-start gap-3">
                  <button
                    type="button"
                    data-reader-focus={`list-${entry.issue_id}`}
                    onClick={() => selectIssue(entry.issue_id)}
                    aria-pressed={selected}
                    aria-label={`Show ${entry.series_name} issue ${entry.issue_number}, position ${entry.position}, in the bounded transit map`}
                    className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-[var(--theme-border)] text-xs font-black text-[var(--theme-text-muted)] hover:border-[var(--theme-continuity-accent)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                  >
                    {entry.position}
                  </button>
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
              </li>
            })}
          </ol>
          <div className="min-w-0">
            <button
              type="button"
              className="action-quiet mb-2 min-h-11 w-full rounded-xl px-3 text-sm font-semibold lg:hidden"
              data-reader-focus="map-toggle"
              aria-expanded={mapOpen}
              aria-controls={mapPanelId}
              onClick={() => setMapOpen((open) => !open)}
            >
              {mapOpen ? 'Hide nearby map' : 'Show nearby map'}
            </button>
            <div id={mapPanelId} className={`${mapOpen ? 'block' : 'hidden'} min-w-0 lg:block`}>
              <ReadingListTransitMap
                view={view}
                cardsByIssue={cardsByIssue}
                selectedIssueId={selectedKey}
                viewport={viewport}
                onViewportChange={setViewport}
                onSelectIssue={selectIssue}
                totalEntryCount={allEntries.length}
              />
            </div>
          </div>
        </div>
        <p role="status" className="sr-only" data-testid="reading-list-transit-announcer">
          {selectedEntry
            ? `Position ${selectedEntry.position} of ${allEntries.length} selected: ${selectedEntry.series_name} #${selectedEntry.issue_number}`
            : ''}
        </p>
        {selectedEntry && (
          <section
            aria-label="Selected issue"
            className="surface-panel rounded-xl p-3"
            data-testid="reading-list-transit-selected"
          >
            <p className="text-[11px] font-black uppercase tracking-wider text-[var(--theme-continuity-accent)]">
              Selected issue
            </p>
            <p className="mt-1 text-sm font-bold text-[var(--theme-text-primary)]">
              Position {selectedEntry.position} · {selectedEntry.series_name} #{selectedEntry.issue_number}
            </p>
            <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
              Status: {availabilityLabel(selectedEntry.availability)}
            </p>
            {selectedBlockers.length > 0 && (
              <ul aria-label="Selected issue blockers" className="mt-2 space-y-1 text-xs text-[var(--theme-text-muted)]">
                {selectedBlockers.map((label) => <li key={label}>{label}</li>)}
              </ul>
            )}
          </section>
        )}
      </div>
    )}
  </section>
}

interface ReaderSnapshot {
  listId: number
  issueId: number | null
  mapOpen: boolean
  viewport: TransitViewport
  y: number
  focus?: string
}
