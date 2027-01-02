import { lazy, Suspense, useEffect, useMemo, useRef, useState } from 'react'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import ContainerQueueActions from '../components/ContainerQueueActions'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import AbandonmentDialog from '../components/AbandonmentDialog'
import { customCBLApi } from '../services/api-custom-cbl'
import { queryKeys } from '../query/queryKeys'
import { invalidateAfterAbandonment } from '../query/cacheEffects'
import { ReadingListIndexGallery } from '../components/readingLists/ReadingListIndexGallery'
import { ReleaseSubscriptionsSection } from '../components/ReleaseSubscriptionsSection'
import { getApiErrorDetail } from '../utils/apiError'

const Browse = lazy(() => import('./CblBrowserPage'))

/** Route an owned rule's editor target into the existing Reading List authoring UI. */
export default function ReadingListEditorPage() {
  const { id } = useParams<{ id: string }>()
  // App renders this same component type for /reading-lists and /reading-lists/:id,
  // so key the page by route identity to reset local state such as the open
  // Following builder when navigation leaves and returns to the route.
  return <ReadingListEditorPageContent key={id ?? 'index'} />
}

function ReadingListEditorPageContent() {
  const { id } = useParams<{ id: string }>()
  const navigate = useNavigate()
  const [params] = useSearchParams()
  const discover = params.get('view') === 'discover'
  const [creatingCustomList, setCreatingCustomList] = useState(false)
  const addReadingListRef = useRef<HTMLAnchorElement>(null)
  const createCustomListRef = useRef<HTMLButtonElement>(null)
  const previousDiscoverRef = useRef(discover)
  const restoreCreateFocusRef = useRef(false)
  const openList = (nextId: number) => navigate(`/reading-lists/${nextId}`)
  const listId = Number(id)
  const valid = Boolean(id && /^\d+$/.test(id) && Number.isSafeInteger(listId) && listId > 0)
  const [abandonOpen, setAbandonOpen] = useState(false)
  const [abandonMode, setAbandonMode] = useState<'whole_list' | 'branch'>('whole_list')
  const [abandonError, setAbandonError] = useState<string | null>(null)
  const queryClient = useQueryClient()
  const listQuery = useQuery({
    queryKey: queryKeys.customCBLs.detail(listId),
    queryFn: () => customCBLApi.get(listId),
    enabled: valid,
  })
  const abandonmentsQuery = useQuery({
    queryKey: queryKeys.customCBLs.abandonments(listId),
    queryFn: () => customCBLApi.listAbandonments(listId),
    // Only a list that loaded has abandonments to read; a deleted one answers 404.
    enabled: valid && listQuery.isSuccess,
  })
  const restoreAbandonment = useMutation({
    mutationFn: (operationId: number) =>
      customCBLApi.restoreAbandonment(listId, operationId),
    onSuccess: async () => {
      setAbandonError(null)
      await invalidateAfterAbandonment(queryClient, listId)
      await queryClient.refetchQueries({ queryKey: queryKeys.customCBLs.abandonments(listId) })
    },
    onError: (reason: unknown) => {
      setAbandonError(getApiErrorDetail(reason) || 'Could not restore this abandonment.')
    },
  })

  useEffect(() => {
    if (previousDiscoverRef.current && !discover && id === undefined) {
      addReadingListRef.current?.focus()
    }
    previousDiscoverRef.current = discover
  }, [discover, id])

  useEffect(() => {
    // Leaving Following for Discover unmounts the builder, so returning to
    // Following must show the gallery instead of a stale open builder.
    if (discover) setCreatingCustomList(false)
  }, [discover])

  useEffect(() => {
    if (creatingCustomList || !restoreCreateFocusRef.current) return
    restoreCreateFocusRef.current = false
    createCustomListRef.current?.focus()
  }, [creatingCustomList])

  const memberThreads = useMemo(() => {
    const entries = listQuery.data?.entries ?? []
    const byId = new Map<number, { id: number; title: string }>()
    for (const entry of entries) {
      if (entry.thread_id > 0 && !byId.has(entry.thread_id)) {
        byId.set(entry.thread_id, { id: entry.thread_id, title: entry.series_name })
      }
    }
    return Array.from(byId.values())
  }, [listQuery.data])

  const listEntries = useMemo(() => listQuery.data?.entries ?? [], [listQuery.data])
  const hasUnreadEntries = listEntries.some(
    (entry) => entry.status === 'unread' && !entry.skipped,
  )
  const activeEntries = useMemo(
    () => listEntries.filter((entry) => !entry.skipped),
    [listEntries],
  )
  const readCount = activeEntries.filter((entry) => entry.status === 'read').length
  const nextUnread = listEntries.find((entry) => !entry.skipped && entry.status !== 'read')
  const readActionLabel =
    activeEntries.length === 0
      ? null
      : nextUnread === undefined
        ? 'Open reading list'
        : readCount > 0
          ? 'Continue reading'
          : 'Start reading'

  const handleAbandoned = async (discarded: boolean) => {
    if (discarded) {
      navigate('/reading-lists')
      return
    }
    await queryClient.refetchQueries({ queryKey: queryKeys.customCBLs.detail(listId) })
    await queryClient.refetchQueries({ queryKey: queryKeys.customCBLs.abandonments(listId) })
  }

  if (id === undefined) {
    return (
      <div className="space-y-4 p-3 md:p-4">
        <h1 className="cover-wall-backing w-fit text-2xl font-bold text-[var(--theme-text-primary)]">Reading Lists</h1>
        <nav aria-label="Reading List views" className="cover-wall-backing flex w-fit gap-3 px-1 font-bold">
          <Link className="inline-flex min-h-11 items-center px-3 aria-[current=page]:underline" aria-current={!discover ? 'page' : undefined} to="/reading-lists">Following</Link>
          <Link className="inline-flex min-h-11 items-center px-3 aria-[current=page]:underline" aria-current={discover ? 'page' : undefined} to="?view=discover">Discover</Link>
        </nav>
        {discover ? (
          <Suspense fallback={<p role="status">Opening Discover…</p>}><Browse /></Suspense>
        ) : (
          <>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h2 className="cover-wall-backing w-fit px-1 text-lg font-black text-[var(--theme-text-primary)]">Following</h2>
              <div className="flex flex-wrap items-center gap-2">
                <Link
                  ref={addReadingListRef}
                  to="/reading-lists?view=discover"
                  className="inline-flex min-h-11 items-center justify-center rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                >
                  Add reading list
                </Link>
                <button
                  ref={createCustomListRef}
                  type="button"
                  onClick={() => setCreatingCustomList(true)}
                  className="action-quiet cover-wall-backing min-h-11 rounded-lg px-4 text-sm font-bold"
                >
                  Create custom list
                </button>
              </div>
            </div>
            {creatingCustomList ? (
              <CustomCBLBuilder
                key="new"
                newListOnly
                onListSelected={openList}
                onCancel={() => {
                  restoreCreateFocusRef.current = true
                  setCreatingCustomList(false)
                }}
              />
            ) : (
              <ReadingListIndexGallery />
            )}
          </>
        )}
      </div>
    )
  }

  if (!valid) {
    return <p role="alert" className="cover-wall-backing w-fit px-1">Reading List not found.</p>
  }

  return (
    <div className="space-y-4 p-3 md:p-4">
      <Link to="/reading-lists" className="cover-wall-backing w-fit px-1 text-sm font-bold text-[var(--theme-text-primary)] underline">All Reading Lists</Link>
      <h1 className="cover-wall-backing w-fit text-2xl font-bold text-[var(--theme-text-primary)]">Edit Reading List</h1>
      {listQuery.data && readActionLabel && (
        <section
          aria-label="Reading progress for this Reading List"
          data-testid="reading-list-start-reading"
          className="surface-panel flex flex-col gap-3 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4 sm:flex-row sm:items-center sm:justify-between"
        >
          <div className="min-w-0">
            <p className="text-sm font-bold text-[var(--theme-text-primary)]">
              {readCount} of {activeEntries.length} read
            </p>
            {nextUnread ? (
              <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
                Next unread: {nextUnread.series_name} #{nextUnread.issue_number}
              </p>
            ) : (
              <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
                Every active issue in this list is read.
              </p>
            )}
          </div>
          <Link
            to={`/reading-lists/${listId}?view=reader`}
            className="inline-flex min-h-11 shrink-0 items-center justify-center rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            {readActionLabel}
          </Link>
        </section>
      )}
      {listQuery.data && (
        <>
          <ContainerQueueActions
            sourceKind="reading_list"
            sourceId={listId}
            sourceName={listQuery.data.name}
            memberThreads={memberThreads}
          />
          <section
            aria-label="Abandon reading for this Reading List"
            className="surface-panel rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4"
          >
            <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
              <div>
                <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Abandon reading</h2>
                <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
                  Stop reading this list's remaining unread series as one action, or from
                  a selected issue onward. Reading history and ratings are kept.
                </p>
                {abandonError && (
                  <p role="alert" className="mt-2 text-sm text-[var(--theme-error)]">
                    {abandonError}
                  </p>
                )}
              </div>
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  onClick={() => { setAbandonMode('whole_list'); setAbandonError(null); setAbandonOpen(true) }}
                  disabled={abandonmentsQuery.isPending}
                  className="min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-4 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
                >
                  Abandon remaining list
                </button>
                {hasUnreadEntries && (
                  <button
                    type="button"
                    onClick={() => { setAbandonMode('branch'); setAbandonError(null); setAbandonOpen(true) }}
                    disabled={abandonmentsQuery.isPending}
                    className="min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-4 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
                  >
                    Abandon downstream branch
                  </button>
                )}
              </div>
            </div>
          </section>

          <AbandonmentDialog
            isOpen={abandonOpen}
            listId={listId}
            listName={listQuery.data.name}
            mode={abandonMode}
            entries={listQuery.data.entries}
            onClose={() => setAbandonOpen(false)}
            onAbandoned={handleAbandoned}
          />

          {(abandonmentsQuery.data?.operations?.length ?? 0) > 0 && (
            <section
              aria-label="Previously abandoned this Reading List"
              className="surface-panel rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4"
            >
              <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
                <div>
                  <h3 className="text-sm font-bold text-[var(--theme-text-primary)]">Restore abandoned reading</h3>
                  <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
                    Reopen a previously abandoned list's future reading. History and
                    ratings are untouched.
                  </p>
                  {abandonError && (
                    <p role="alert" className="mt-2 text-xs text-[var(--theme-error)]">{abandonError}</p>
                  )}
                </div>
                <div className="flex flex-wrap gap-2">
                  {abandonmentsQuery.data!.operations.map((operation) => (
                    <button
                      key={operation.id}
                      type="button"
                      disabled={restoreAbandonment.isPending}
                      onClick={() => void restoreAbandonment.mutate(operation.id)}
                      className="min-h-11 rounded-xl border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
                    >
                      {restoreAbandonment.isPending ? 'Restoring…' : `Restore ${operation.mode.replace('_', ' ')}`}
                    </button>
                  ))}
                </div>
              </div>
            </section>
          )}
        </>
      )}
      <CustomCBLBuilder key={listId} initialListId={listId} lockListSelection onListSelected={openList} />
      <ReleaseSubscriptionsSection listId={listId} />
    </div>
  )
}
