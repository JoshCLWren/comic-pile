import { lazy, Suspense, useMemo } from 'react'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import ContainerQueueActions from '../components/ContainerQueueActions'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { customCBLApi } from '../services/api-custom-cbl'
import { queryKeys } from '../query/queryKeys'
import { ReadingListIndexGallery } from '../components/readingLists/ReadingListIndexGallery'
import { ReleaseSubscriptionsSection } from '../components/ReleaseSubscriptionsSection'

const Browse = lazy(() => import('./CblBrowserPage'))

/** Route an owned rule's editor target into the existing Reading List authoring UI. */
export default function ReadingListEditorPage() {
  const { id } = useParams<{ id: string }>()
  const navigate = useNavigate()
  const [params] = useSearchParams()
  const discover = params.get('view') === 'discover'
  const openList = (nextId: number) => navigate(`/reading-lists/${nextId}`)
  const listId = Number(id)
  const valid = Boolean(id && /^\d+$/.test(id) && Number.isSafeInteger(listId) && listId > 0)
  const listQuery = useQuery({
    queryKey: queryKeys.customCBLs.detail(listId),
    queryFn: () => customCBLApi.get(listId),
    enabled: valid,
  })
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

  if (id === undefined) {
    return (
      <div className="space-y-4 p-3 md:p-4">
        <h1 className="text-2xl font-bold text-[var(--theme-text-primary)]">Reading Lists</h1>
        <nav aria-label="Reading List views" className="flex gap-3 font-bold">
          <Link className="inline-flex min-h-11 items-center px-3 aria-[current=page]:underline" aria-current={!discover ? 'page' : undefined} to="/reading-lists">Following</Link>
          <Link className="inline-flex min-h-11 items-center px-3 aria-[current=page]:underline" aria-current={discover ? 'page' : undefined} to="?view=discover">Discover</Link>
        </nav>
        {discover ? (
          <Suspense fallback={<p role="status">Opening Discover…</p>}><Browse /></Suspense>
        ) : (
          <>
            <ReadingListIndexGallery />
            <CustomCBLBuilder key="index" initiallyOpen onListSelected={openList} />
          </>
        )}
      </div>
    )
  }

  if (!valid) {
    return <p role="alert">Reading List not found.</p>
  }

  return (
    <div className="space-y-4 p-3 md:p-4">
      <Link to="/reading-lists" className="text-sm font-bold text-[var(--theme-text-primary)] underline">All Reading Lists</Link>
      <h1 className="text-2xl font-bold text-[var(--theme-text-primary)]">Edit Reading List</h1>
      {listQuery.data && (
        <ContainerQueueActions
          sourceKind="reading_list"
          sourceId={listId}
          sourceName={listQuery.data.name}
          memberThreads={memberThreads}
        />
      )}
      <CustomCBLBuilder key={listId} initialListId={listId} lockListSelection onListSelected={openList} />
      <ReleaseSubscriptionsSection listId={listId} />
    </div>
  )
}
