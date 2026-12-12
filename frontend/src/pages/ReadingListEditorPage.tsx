import { useMemo } from 'react'
import { Link, useNavigate, useParams } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import ContainerQueueActions from '../components/ContainerQueueActions'
import StopReadingAction from '../components/StopReadingAction'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { customCBLApi } from '../services/api-custom-cbl'
import { queryKeys } from '../query/queryKeys'
import { ReadingListIndexGallery } from '../components/readingLists/ReadingListIndexGallery'
import { SharedDefinitions } from '../components/readingLists/SharedDefinitions'

/** Route an owned rule's editor target into the existing Reading List authoring UI. */
export default function ReadingListEditorPage() {
  const { id } = useParams<{ id: string }>()
  const navigate = useNavigate()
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
        <p className="text-sm text-[var(--theme-text-muted)]">Find, create, or reopen your saved Reading Lists, including lists not attached to a plan.</p>
        <ReadingListIndexGallery />
        <SharedDefinitions />
        <CustomCBLBuilder key="index" initiallyOpen onListSelected={openList} />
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
      {listQuery.data && (
        <section aria-label="Stop reading this list" className="surface-panel rounded-xl p-4">
          <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Stop reading</h2>
          <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
            Abandon the remaining list in one action. To stop just one series, use Stop
            reading on its card instead.
          </p>
          <div className="mt-2">
            <StopReadingAction intent="whole_list" listId={listId} listName={listQuery.data.name} />
          </div>
        </section>
      )}
      <CustomCBLBuilder key={listId} initialListId={listId} lockListSelection onListSelected={openList} />
    </div>
  )
}
