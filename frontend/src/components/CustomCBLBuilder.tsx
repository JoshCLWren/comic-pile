import { ReadingListReader } from './ReadingListReader'
import { useSharedListLookup } from './readingLists/sharedDefinitionQueries'
import { SharedEditor } from './readingLists/SharedEditor'
import { SharedDefinitionCheck } from './readingLists/SharedDefinitionCheck'
import { FormEvent, KeyboardEvent, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router-dom'
import { applyCreatedCustomCBL, applyUpdatedCustomCBL, applyDeletedCustomCBL, setReplacementUndoSnapshot } from '../query/cacheEffects'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'
import { useReadingListsCrossTabSync } from '../hooks/useReadingListsCrossTabSync'
import { useReplacementUndoSnapshot } from '../hooks/useReplacementUndoSnapshot'
import { queryKeys } from '../query/queryKeys'
import Modal from './Modal'
import { requestSemanticScroll } from '../scroll/scrollCoordinator'
import { getAppScrollElement } from '../scroll/appScrollElement'
import {
  customCBLApi, buildReplacementUndoPayload, type CustomCBL, type CustomCBLEntry, type CustomCBLIssueSearchResult, type CustomCBLWrite,
  type ReadingListEntryIntent, type ReadingListGate, type ReadingListMode, type ReadingListPredecessorChange,
  type ReplacementUndoSnapshot,
} from '../services/api-custom-cbl'
import { preferencesApi } from '../services/api-preferences'
import type { IssueReadRateResponse } from '../services/issueCardsApi'
import { cblSourcesApi, type CBLSourceListDiscoveryItem } from '../services/api-cbl-sources'
import CblReplaceReviewPanel from './CblReplaceReviewPanel'
import ReadingListEntryCard from './ReadingListEntryCard'
import { useStopReadingDialog } from '../hooks/useStopReadingDialog'
import ReadingListOrderCorrection from './ReadingListOrderCorrection'
import ReadingListPositionSummary from './ReadingListPositionSummary'
import ReadingListSaveBar from './ReadingListSaveBar'
import CustomCBLChangePreview from './CustomCBLChangePreview'
import { ComicIssueCover } from './ComicIssueCard'
import ReadingListSeriesSkipControls from './ReadingListSeriesSkipControls'
import ReadingListSkippedManager from './ReadingListSkippedManager'
import ReadingListEntryFinder from './readingLists/ReadingListEntryFinder'
import ReadingListWaitConfirmationDialog from './ReadingListWaitConfirmationDialog'
import { buildReplacementModel } from '../utils/readingListReplacementModel'
import { describeReplacementError } from '../utils/readingListReplacementCommit'
import { useReplacementCommit, useReplacementPreview } from '../hooks/useReadingListReplacement'
import { getReadingListProgressIndex } from '../utils/readingListProgress'
import { captureEditorViewport, restoreEditorViewport, type EditorViewport } from '../utils/readingListEditorViewport'
import { positionWaitText, useSavedReadingList } from '../utils/readingListPosition'

import ConfirmDialog from './ConfirmDialog'
import { computeEntryRequirements, decodeCustomCBLError, describeCyclePath } from '../utils/readingListAuthoring'
import {
  buildWritePayload,
  computeSemanticPreview,
  draftEntry,
  findMatchedEntries,
  reconcileEntryReadStatus,
  messageFor,
  moveEntryRelativeToEntry,
  normalizePositions,
  reconcileEntryTitles,
  sameEntries,
  visiblePageForIndex,
} from './customCBLBuilderHelpers'
interface CustomCBLBuilderProps {
  initialListId?: number
  /** When true, keep the editor bound to initialListId and prevent switching lists. */
  lockListSelection?: boolean
  /** Open the standalone list chooser even when no list has been selected. */
  initiallyOpen?: boolean
  /** Standalone routes own the selected list ID, including newly created lists. */
  onListSelected?: (listId: number) => void
  disabled?: boolean
  onPendingChange?: (pending: boolean) => void
}
const DEFAULT_MODE: ReadingListMode = 'strict'
const DEFAULT_GATE: ReadingListGate = 'none'
const ENTRY_PAGE_SIZE = 30
/**
 * Raised when another save changed the list after the replacement Undo snapshot
 * was taken. Applying that snapshot would silently discard the later edits.
 */
class StaleReadingListUndoError extends Error {
  constructor() {
    super('This Reading List changed after the replacement, so Undo is no longer available. Nothing was changed.')
    this.name = 'StaleReadingListUndoError'
  }
}
export default function CustomCBLBuilder({
  initialListId,
  lockListSelection = false,
  initiallyOpen = false,
  onListSelected,
  disabled = false,
  onPendingChange,
}: CustomCBLBuilderProps) {
  const queryClient = useQueryClient()
  const [searchParams, setSearchParams] = useSearchParams()
  // A Thread rename committed in another tab must reach this open editor before
  // the 30s staleTime expires (#5862). The reader query is refreshed by the
  // same cache invalidation; the draft below reconciles only its series titles.
  useReadingListsCrossTabSync()
  const issueSearchInput = useRef<HTMLInputElement>(null)
  const customCBLHeadingRef = useRef<HTMLHeadingElement>(null)
  const deleteReturnFocusRef = useRef<HTMLElement | null>(null)
  const issueSearchResults = useRef<HTMLDivElement>(null)
  const listNavigationRef = useRef<HTMLDivElement>(null)
  const pendingNavigationFocusRef = useRef<number | null>(null)
  // Both reseeds keep scroll; only Refresh preserves the reader's page.
  const reseedRef = useRef<{ kind: 'refresh' | 'discard'; viewport: EditorViewport } | null>(null)
  /** DOM elements of rendered list rows, keyed by issue id. */
  const entryElementsRef = useRef(new Map<number, HTMLLIElement>())
  // Same-tick duplicate-submit guard. React state is not synchronous, so two
  // activations before a re-render both see the old `isPending`; this ref is
  // released exactly when the mutation settles.
  const saveLockRef = useRef(false)
  // Issue id whose row must be scrolled to and focused. Kept in state so a
  // reveal request re-runs the reveal effect even when no other input changed.
  const [pendingRevealIssueId, setPendingRevealIssueId] = useState<number | null>(null)
  // Canonical List routes use the URL as the source of truth so a recovery link
  // back to this same route actually closes the reader and reveals the editor.
  const readerOpen = searchParams.get('view') === 'reader'
  const [open, setOpen] = useState(initiallyOpen || initialListId !== undefined)
  const [selectedId, setSelectedId] = useState<number | null>(initialListId ?? null)
  const stopReading = useStopReadingDialog()
  const [loadedListId, setLoadedListId] = useState<number | null>(null)
  const [draftBaseline, setDraftBaseline] = useState<CustomCBL | null>(null)
  const [newName, setNewName] = useState('')
  const [name, setName] = useState('')
  const [description, setDescription] = useState('')
  const [mode, setMode] = useState<ReadingListMode>(DEFAULT_MODE)
  // #7229: the reader-owned preferred default for future new lists. The
  // preference is account-level, so it is read once per mount; `null` means
  // it has not loaded (or failed) and the strict default stands. Changing it
  // here persists it through the same preferences endpoint the backend reads
  // on creation and adoption.
  const [preferredDefaultMode, setPreferredDefaultMode] = useState<ReadingListMode | null>(null)
  useEffect(() => {
    let cancelled = false
    preferencesApi.get().then((prefs) => {
      const m = prefs?.default_reading_list_mode
      if (!cancelled && (m === 'strict' || m === 'loose' || m === 'unordered')) {
        setPreferredDefaultMode(m)
      }
    }).catch(() => {})
    return () => { cancelled = true }
  }, [])
  // A new, unsaved list preselects the preferred default; a loaded list keeps
  // its own mode.
  useEffect(() => {
    if (preferredDefaultMode === null || loadedListId !== null) return
    setMode((current) => (current === DEFAULT_MODE ? preferredDefaultMode : current))
  }, [preferredDefaultMode, loadedListId])
  const savePreferredDefaultMode = (next: ReadingListMode) => {
    setPreferredDefaultMode(next)
    preferencesApi.patch({ default_reading_list_mode: next }).catch(() => {
      // Keep the local choice visible; a later reload reconciles with the server.
    })
  }
  const [entries, setEntries] = useState<CustomCBLEntry[]>([])
  const [entrySearch, setEntrySearch] = useState('')
  const [entryPage, setEntryPage] = useState(0)
  const [jumpPosition, setJumpPosition] = useState('')
  const [expandedEntryOptions, setExpandedEntryOptions] = useState<number | null>(null)
  const [moveDestinations, setMoveDestinations] = useState<Record<number, string>>({})
  const [moveTargets, setMoveTargets] = useState<Record<number, string>>({})
  const [issueQuery, setIssueQuery] = useState('')
  const [submittedIssueQuery, setSubmittedIssueQuery] = useState('')
  const [insertAt, setInsertAt] = useState<{ index: number; position: 'before' | 'after' } | null>(null)
  const [message, setMessage] = useState<string | null>(null)
  const [exportError, setExportError] = useState<Error | null>(null)
  const [replaceOpen, setReplaceOpen] = useState(false)
  const [cblQuery, setCblQuery] = useState('')
  const [cblSubmittedQuery, setCblSubmittedQuery] = useState('')
  const [cblSource, setCblSource] = useState<CBLSourceListDiscoveryItem | null>(null)
  const [undoList, setUndoList] = useState<CustomCBL | null>(null)
  const undoPayload = useMemo(() => undoList ? buildWritePayload(undoList.name, undoList.description ?? '', undoList.mode ?? DEFAULT_MODE, undoList.entries, null) : null, [undoList])
  const [undoBaseline, setUndoBaseline] = useState<string | null>(null)
  const [undoConfirmation, setUndoConfirmation] = useState<
    ReadingListPredecessorChange[] | null
  >(null)
  const replacementUndoQuery = useReplacementUndoSnapshot(selectedId)
  const [replacementUndo, setReplacementUndo] = useState<ReplacementUndoSnapshot | null>(null)
  useEffect(() => {
    setReplacementUndo(replacementUndoQuery.data ?? null)
  }, [replacementUndoQuery.data])
  const [replaceError, setReplaceError] = useState<string | null>(null)
  const [confirmDeleteOpen, setConfirmDeleteOpen] = useState(false)
  const listsQuery = useQuery({
    queryKey: queryKeys.customCBLs.list(),
    queryFn: customCBLApi.list,
    enabled: open,
  })
  const detailQuery = useQuery({
    queryKey: selectedId ? queryKeys.customCBLs.detail(selectedId) : queryKeys.customCBLs.detail(0),
    queryFn: () => {
      if (!selectedId) throw new Error('Choose a custom CBL first.')
      return customCBLApi.get(selectedId)
    },
    enabled: selectedId !== null,
  })
  const issueSearchQuery = useQuery({
    queryKey: queryKeys.customCBLs.issueSearch(submittedIssueQuery),
    queryFn: () => customCBLApi.searchIssues(submittedIssueQuery),
    enabled: selectedId !== null && submittedIssueQuery.length > 0,
  })
  const cblSourcesQuery = useQuery({
    queryKey: queryKeys.cblSources.search(cblSubmittedQuery),
    queryFn: () => cblSourcesApi.discover(cblSubmittedQuery),
    enabled: open && replaceOpen && cblSubmittedQuery.length > 0,
  })
  const cblPreviewQuery = useQuery({
    queryKey: cblSource
      ? queryKeys.cblSources.preview(cblSource.id)
      : queryKeys.cblSources.preview(0),
    queryFn: () => {
      if (!cblSource) throw new Error('Choose a CBL source first.')
      return cblSourcesApi.preview(cblSource.id)
    },
    enabled: open && replaceOpen && cblSource !== null,
  })
  // Version and source tokens for the transactional commit come from the
  // server preview of this exact list and source.
  const replacementPreview = useReplacementPreview(
    open && replaceOpen ? selectedId : null,
    cblSource?.id ?? null,
  )
  useEffect(() => {
    const list = detailQuery.data
    if (!list) return
    // Only (re)seed the form when the selected list identity changes. React Query
    // can emit new data for the same list (refetch, cache write, or the second
    // run this effect triggers via setLoadedListId); reseeding then would discard
    // in-progress mode/gate/skip edits before the reader saves them.
    if (list.id === loadedListId) return
    const reseed = reseedRef.current
    reseedRef.current = null
    setDraftBaseline(list)
    setName(list.name)
    setDescription(list.description ?? '')
    setMode(list.mode ?? DEFAULT_MODE)
    setEntries(normalizePositions(list.entries))
    setEntrySearch('')
    if (reseed?.kind === 'refresh') {
      // Stale-write refresh reloads authoritative content but must not jump the
      // reader back to the progress page or move their scroll (#6925).
      setEntryPage(reseed.viewport.page)
      setPendingRevealIssueId(null)
    } else {
      const progressIndex = getReadingListProgressIndex(list.entries)
      setEntryPage(visiblePageForIndex(list.entries, progressIndex, ENTRY_PAGE_SIZE))
      // Discard keeps the captured offset and must not reveal the progress row (#6925).
      setPendingRevealIssueId(reseed ? null : list.entries[progressIndex]?.issue_id ?? null)
    }
    if (reseed) restoreEditorViewport(reseed.viewport)
    setJumpPosition('')
    setExpandedEntryOptions(null)
    setMoveDestinations({})
    setMoveTargets({})
    setInsertAt(null)
    setLoadedListId(list.id)
    setMessage(null)
    setExportError(null)
  }, [detailQuery.data, loadedListId])
  // Fresh server data can arrive without changing the list identity (a
  // cross-tab Thread rename, a focus refresh, or an ordinary refetch). Seed
  // above intentionally skips that case to protect in-progress edits, so
  // reconcile just the canonical series titles here (#5862).
  useEffect(() => {
    const list = detailQuery.data
    if (!list || list.id !== selectedId) return
    setEntries((current) => reconcileEntryTitles(current, list.entries))
  }, [detailQuery.data, selectedId])
  // The hook revalidates the durable server snapshot on mount so a reload or
  // remount restores the affordance; its select() enforces the exact-list guard.
  const createMutation = useMutation({
    mutationFn: () => customCBLApi.create({ name: newName.trim(), issue_ids: [] }),
    onSuccess: async (created) => {
      await applyCreatedCustomCBL(queryClient, created)
      if (onListSelected) {
        onListSelected(created.id)
        return
      }
      saveMutation.reset()
      setSelectedId(created.id)
      setNewName('')
      setMessage('Custom CBL created.')
    },
  })
  const saveMutation = useMutation({
    mutationFn: ({ confirmed }: { confirmed: ReadingListPredecessorChange[] | null; undo?: CustomCBL | null }) => {
      if (!selectedId) throw new Error('Choose a custom CBL first.')
      return customCBLApi.update(
        selectedId,
        buildWritePayload(name, description, mode, entries, confirmed, null, persisted?.updated_at ?? null),
      )
    },
    onSettled: () => {
      saveLockRef.current = false
    },
    onSuccess: async (saved, variables) => {
      await applyUpdatedCustomCBL(queryClient, saved)
      setDraftBaseline(saved)
      setName(saved.name)
      setDescription(saved.description ?? '')
      setEntries(normalizePositions(saved.entries))
      setMode(saved.mode ?? DEFAULT_MODE)
      // A newer save supersedes a committed replacement snapshot for this list.
      setReplacementUndoSnapshot(queryClient, saved.id, null)
      setReplacementUndo(null)
      if (variables.undo) {
        setUndoList(variables.undo)
        setUndoBaseline(saved.updated_at)
      } else {
        setUndoList(null)
        setUndoBaseline(null)
      }
      setMessage('Custom CBL saved.')
    },
  })
  const deleteMutation = useMutation({
    mutationFn: (listId: number) => customCBLApi.delete(listId),
    onSuccess: async () => {
      // Install the stable target before cache changes so every completion
      // render restores focus to a connected element after the trigger unmounts.
      deleteReturnFocusRef.current = customCBLHeadingRef.current
      if (selectedId) {
        await applyDeletedCustomCBL(queryClient, selectedId)
        setReplacementUndoSnapshot(queryClient, selectedId, null)
      }
      setReplacementUndo(null)
      saveMutation.reset()
      setConfirmDeleteOpen(false)
      setSelectedId(null)
      setLoadedListId(null)
      setName('')
      setDescription('')
      setMode(preferredDefaultMode ?? DEFAULT_MODE)
      setEntries([])
      setMessage('Custom CBL deleted.')
    },
  })
  const replaceMutation = useReplacementCommit(
    async ({ saved, undo, sourceLabel }) => {
      await applyUpdatedCustomCBL(queryClient, saved)
      setDraftBaseline(saved)
      setName(saved.name)
      setDescription(saved.description ?? '')
      setEntries(normalizePositions(saved.entries))
      setMode(saved.mode ?? DEFAULT_MODE)
      // Only the server snapshot is authoritative for replacement Undo; the
      // client-side save snapshot from an earlier edit must not be reused.
      setReplacementUndoSnapshot(queryClient, undo.listId, undo)
      setReplacementUndo(undo)
      setUndoList(null)
      setUndoBaseline(null)
      setUndoConfirmation(null)
      setReplaceOpen(false)
      setCblSource(null)
      setCblSubmittedQuery('')
      setCblQuery('')
      setReplaceError(null)
      setMessage(
        `Replaced this Reading List from ${sourceLabel}. Read history and ratings were not changed.`,
      )
      onListSelected?.(undo.listId)
    },
    (error) =>
      setReplaceError(
        describeReplacementError(error, 'Unable to replace this Reading List from the chosen CBL.'),
      ),
  )
  const undoReplacementMutation = useMutation({
    mutationFn: async ({
      snapshot,
      payload,
      confirmed,
    }: {
      snapshot?: ReplacementUndoSnapshot
      payload?: CustomCBLWrite
      confirmed?: ReadingListPredecessorChange[] | null
    }) => {
      if (!selectedId) throw new Error('Choose a custom CBL first.')
      if (snapshot) {
        if (snapshot.listId !== selectedId) throw new StaleReadingListUndoError()
        // The server restores only this snapshot's entries, order, gating and
        // overlap choices; its version guard rejects a later edit atomically.
        await customCBLApi.replacementUndo(snapshot.listId, buildReplacementUndoPayload(snapshot))
        return customCBLApi.get(snapshot.listId)
      }
      if (!payload) throw new Error('No reversible Undo snapshot is available.')
      const current = await customCBLApi.get(selectedId)
      if (undoBaseline !== null && current.updated_at !== undoBaseline) {
        throw new StaleReadingListUndoError()
      }
      // Restoring an ordinary save can re-change stored waits, so the same
      // confirmation contract applies on that path.
      const body: CustomCBLWrite = { ...payload, expected_updated_at: current.updated_at }
      if (confirmed) body.confirmed_predecessor_changes = confirmed
      return customCBLApi.update(selectedId, body)
    },
    onSuccess: async (saved) => {
      await applyUpdatedCustomCBL(queryClient, saved)
      setDraftBaseline(saved)
      setName(saved.name)
      setDescription(saved.description ?? '')
      setEntries(normalizePositions(saved.entries))
      setMode(saved.mode ?? DEFAULT_MODE)
      const listId = selectedId ?? saved.id
      setReplacementUndoSnapshot(queryClient, listId, null)
      setReplacementUndo(null)
      setUndoList(null)
      setUndoBaseline(null)
      setUndoConfirmation(null)
      setReplaceError(null)
      setMessage('Restored the previous list membership and order. Read history and ratings were not changed.')
      onListSelected?.(listId)
    },
    onError: (error) => {
      const detail = decodeCustomCBLError(error)
      if (
        detail.code === 'reading_list_predecessor_confirmation_required' &&
        detail.predecessorChanges.length > 0
      ) {
        // An ordinary save restore still needs its explicit wait confirmation.
        setUndoConfirmation(detail.predecessorChanges)
        setReplaceError(null)
        return
      }
      const staleUndo = error instanceof StaleReadingListUndoError
        || detail.code === 'replacement_undo_stale'
        || (detail.message?.includes('No reversible replacement snapshot') ?? false)
      if (staleUndo) {
        if (selectedId !== null) setReplacementUndoSnapshot(queryClient, selectedId, null)
        setReplacementUndo(null)
        setUndoList(null)
        setUndoBaseline(null)
      }
      setUndoConfirmation(null)
      setReplaceError(staleUndo
        ? 'Undo is no longer available. This Reading List changed after the replacement; nothing was changed.'
        : messageFor(error, 'Unable to undo this Reading List replacement.'))
    },
  })
  const isPending = createMutation.isPending || saveMutation.isPending || deleteMutation.isPending || replaceMutation.isPending || undoReplacementMutation.isPending
  useEffect(() => {
    onPendingChange?.(isPending)
    return () => onPendingChange?.(false)
  }, [isPending, onPendingChange])
  // The draft and its concurrency token must describe the same revision. A
  // background refetch can update the cache without reseeding the draft.
  const persisted = draftBaseline?.id === selectedId ? draftBaseline : null
  const sharedLookup = useSharedListLookup(open ? selectedId : null)
  const shared = sharedLookup.shared
  const dirty = useMemo(() => {
    if (!persisted) return false
    return (
      name.trim() !== persisted.name ||
      (description.trim() || '') !== (persisted.description ?? '') ||
      mode !== (persisted.mode ?? DEFAULT_MODE) ||
      !sameEntries(entries, persisted.entries)
    )
  }, [description, entries, mode, name, persisted])
  const saveDraft = (confirmed: ReadingListPredecessorChange[] | null) => {
    if (saveLockRef.current || saveMutation.isPending) return
    saveLockRef.current = true
    // The reader moved on to Save: a page change's pending focus must not pull focus off the save bar (#6925).
    pendingNavigationFocusRef.current = null
    saveMutation.mutate({ confirmed, undo: persisted })
  }
  const discardDraft = () => {
    // The reader moved on to Discard: a page change's pending focus must not pull focus off the save bar (#6925).
    pendingNavigationFocusRef.current = null
    saveMutation.reset()
    setMessage(null)
    // The reseed from the saved list must not lose the reader's scroll offset (#6925).
    reseedRef.current = { kind: 'discard', viewport: captureEditorViewport(currentPage) }
    setLoadedListId(null)
  }
  const entryNames = useMemo(() => {
    const names = new Map<number, string>()
    for (const entry of entries) names.set(entry.issue_id, `${entry.series_name} #${entry.issue_number}`)
    return names
  }, [entries])
  const requirements = useMemo(() => computeEntryRequirements(mode, entries), [mode, entries])
  const persistedRequirements = useMemo(
    () => (persisted ? computeEntryRequirements(persisted.mode ?? DEFAULT_MODE, persisted.entries) : new Map<number, number[]>()),
    [persisted],
  )
  const savedReader = useSavedReadingList(open ? selectedId : null)
  const savedRows = useMemo(() => new Map((savedReader.data?.entries ?? []).map((entry) => [entry.issue_id, entry])), [savedReader.data])
  const semanticPreview = useMemo(
    () => computeSemanticPreview(entries, persisted, dirty, requirements, persistedRequirements),
    [dirty, entries, persisted, persistedRequirements, requirements],
  )
  const saveErrorDetail = useMemo(
    () => (saveMutation.error ? decodeCustomCBLError(saveMutation.error) : null),
    [saveMutation.error],
  )
  const createErrorDetail = useMemo(
    () => createMutation.error ? decodeCustomCBLError(createMutation.error) : null,
    [createMutation.error],
  )
  const createCycleError = createErrorDetail?.code === 'reading_list_cycle'
    ? describeCyclePath(createErrorDetail.cyclePath, () => 'An affected comic', 'create')
    : null
  const cycleEditorLinks = new Map<number, string>()
  if (createCycleError) {
    for (const edge of createErrorDetail?.cyclePath ?? []) {
      if (!edge.prerequisite_origin) continue
      if (edge.source_thread_id && edge.source_issue_name) cycleEditorLinks.set(edge.source_thread_id, edge.source_issue_name)
      if (edge.target_thread_id && edge.target_issue_name) cycleEditorLinks.set(edge.target_thread_id, edge.target_issue_name)
    }
  }
  const confirmationChanges =
    saveErrorDetail?.code === 'reading_list_predecessor_confirmation_required' &&
    saveErrorDetail.predecessorChanges.length > 0
      ? saveErrorDetail.predecessorChanges
      : null
  const cycleError = useMemo(() => {
    if (saveErrorDetail?.code !== 'reading_list_cycle') return null
    const resolveName = (issueId: number) => entryNames.get(issueId) ?? `Issue #${issueId}`
    return describeCyclePath(saveErrorDetail.cyclePath, resolveName)
  }, [entryNames, saveErrorDetail])
  const staleWriteError = saveErrorDetail?.code === 'reading_list_stale_write'
    ? (saveErrorDetail.message ?? 'This Reading List changed since you loaded it. Refresh to review the latest version, then reapply your edit.')
    : null
  const matchedEntries = useMemo(() => findMatchedEntries(entries, entrySearch), [entries, entrySearch])
  const pageCount = Math.max(1, Math.ceil(matchedEntries.length / ENTRY_PAGE_SIZE))
  const currentPage = Math.min(entryPage, pageCount - 1)
  const visibleEntries = matchedEntries.slice(currentPage * ENTRY_PAGE_SIZE, (currentPage + 1) * ENTRY_PAGE_SIZE)
  // Only canonical owned issue ids may enter the shared card batch: a legacy
  // placeholder or provider-only row must never request or render a card (#5905).
  const issueCards = useIssueCards(
    visibleEntries
      .map(({ entry }) => entry.issue_id)
      .filter((id): id is number => Number.isInteger(id) && id > 0),
    { enabled: open },
  )
  const cardsByIssue = indexIssueCards(issueCards.data)
  // A page change may replace the navigation surface when its next card batch
  // finishes loading. Restore focus after React commits the new DOM so keyboard
  // readers stay in the list instead of silently falling back to <body>.
  useLayoutEffect(() => {
    if (pendingNavigationFocusRef.current !== currentPage) return
    listNavigationRef.current?.focus({ preventScroll: true })
    // Keep the intent through the in-flight metadata refresh. The next commit
    // reasserts focus if the navigation node was replaced while cards loaded.
    if (!issueCards.isFetching) pendingNavigationFocusRef.current = null
  }, [currentPage, issueCards.isFetching, issueCards.data, entries])
  const skippedCount = useMemo(() => entries.reduce((count, entry) => count + (entry.skipped ? 1 : 0), 0), [entries])
  const progressIndex = getReadingListProgressIndex(entries)
  const progressIssue = entries[progressIndex]
  const nextUnreadIssueId = entries.find((entry) => !entry.skipped && entry.status === 'unread')?.issue_id
  useLayoutEffect(() => {
    // A direct reader URL must not move keyboard focus into the hidden authoring UI.
    if (readerOpen) return
    // Reveal the pending target once its row renders; exactly one scroll effect runs.
    const revealId = pendingRevealIssueId
    if (revealId == null) return
    const target = entryElementsRef.current.get(revealId)
    if (!target) return
    setPendingRevealIssueId(null)
    requestSemanticScroll(() => {
      // Center within the app scroller (#root) only: scrollIntoView chains
      // through the window when centering overshoots the scroller range in
      // short filtered content, shifting #root's box and clipping the sticky
      // position summary pinned to its top (#6737 review F1).
      const scroller = getAppScrollElement()
      if (scroller && scroller.contains(target)) {
        const targetRect = target.getBoundingClientRect()
        const scrollerRect = scroller.getBoundingClientRect()
        scroller.scrollTo({
          top: scroller.scrollTop + (targetRect.top - scrollerRect.top) - (scrollerRect.height - targetRect.height) / 2,
        })
      } else {
        target.scrollIntoView?.({ block: 'center' })
      }
      target.focus({ preventScroll: true })
    })
  }, [entries, currentPage, entrySearch, visibleEntries, readerOpen, pendingRevealIssueId])
  // A confirmed direct read/unread changes global issue state, but the editor's
  // staged draft is intentionally not re-seeded from a background detail refetch
  // (#5537). Adopt only the committed status so the Current position banner and
  // the row badge agree immediately without discarding unsaved list edits.
  const reconcileDirectIssueStatus = useCallback((response: IssueReadRateResponse) => {
    const status = response.issue.status
    if (status !== 'read' && status !== 'unread') return
    const issueId = response.issue.issue_id
    setEntries((current) => reconcileEntryReadStatus(current, issueId, status))
    setDraftBaseline((current) => current && current.id === selectedId
      ? { ...current, entries: reconcileEntryReadStatus(current.entries, issueId, status) }
      : current)
  }, [selectedId])
  const revealPosition = (issueId: number, index: number) => {
    const matchedIndex = matchedEntries.findIndex(({ entry }) => entry.issue_id === issueId)
    if (matchedIndex < 0) setEntrySearch('')
    setEntryPage(matchedIndex < 0 ? visiblePageForIndex(entries, index, ENTRY_PAGE_SIZE) : Math.floor(matchedIndex / ENTRY_PAGE_SIZE))
    setPendingRevealIssueId(issueId)
  }
  const returnToProgress = () => {
    if (progressIssue) revealPosition(progressIssue.issue_id, progressIndex)
  }
  const focusListStart = () => {
    const target = listNavigationRef.current
    target?.scrollIntoView?.({ block: 'start' })
    target?.focus({ preventScroll: true })
  }
  const goToPage = (page: number) => {
    const targetPage = Math.max(0, Math.min(pageCount - 1, page))
    pendingNavigationFocusRef.current = targetPage
    setEntryPage(targetPage)
    focusListStart()
  }
  const searchResults = (issueQuery.trim() === submittedIssueQuery ? issueSearchQuery.data ?? [] : [])
    .filter((candidate) => !entries.some((entry) => entry.issue_id === candidate.issue_id))
    .sort((a, b) => a.series_name.localeCompare(b.series_name) || a.thread_id - b.thread_id)

  // Search results have exact owned issue ids. Batch their covers independently
  // of the saved-entry page so no result triggers a per-row fetch. Rows without
  // a canonical id are dropped before the batch so they cannot fabricate one.
  const searchResultCards = useIssueCards(
    searchResults
      .map((candidate) => candidate.issue_id)
      .filter((id): id is number => Number.isInteger(id) && id > 0),
    { enabled: open },
  )
  const searchResultCardsById = indexIssueCards(searchResultCards.data)

  // Series IDs are always shown so same-titled series stay distinct and identifiable.

  const create = (event: FormEvent) => {
    event.preventDefault()
    if (!newName.trim() || disabled || isPending) return
    setMessage(null)
    createMutation.mutate()
  }
  const search = (event: FormEvent) => {
    event.preventDefault()
    const next = issueQuery.trim()
    if (!next || disabled || isPending) return
    setSubmittedIssueQuery(next)
  }
  const addIssue = (candidate: CustomCBLIssueSearchResult) => {
    const anchor = insertAt
    let targetIndex = entries.length
    if (anchor) {
      const base = anchor.position === 'before' ? anchor.index : anchor.index + 1
      targetIndex = Math.max(0, Math.min(entries.length, base))
    }
    setEntries((current) => {
      const next = [...current]
      const insertIndex = anchor
        ? Math.max(0, Math.min(current.length, anchor.position === 'before' ? anchor.index : anchor.index + 1))
        : current.length
      next.splice(insertIndex, 0, draftEntry(candidate, insertIndex))
      return normalizePositions(next)
    })
    const label = `${candidate.series_name} #${candidate.issue_number}`
    setMessage(
      anchor
        ? `Inserted ${label} at position ${targetIndex + 1}. Save to keep your changes.`
        : `Added ${label} to this list. Save to keep your changes.`,
    )
    setEntrySearch('')
    setEntryPage(Math.floor(targetIndex / ENTRY_PAGE_SIZE))
    setInsertAt(null)
    issueSearchInput.current?.focus()
  }
  const focusSearchResult = (event: KeyboardEvent<HTMLElement>, fromInput = false) => {
    const buttons = Array.from(issueSearchResults.current?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? [])
    if (event.key === 'Escape' && !fromInput) {
      event.preventDefault()
      issueSearchInput.current?.focus()
      return
    }
    if (buttons.length === 0) return
    if (fromInput && event.key === 'Enter') {
      // Results already belong to this query: do not resubmit or add an
      // unintended issue. Enter adds only when a result button has focus.
      event.preventDefault()
      buttons[0].focus()
      return
    }
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
    event.preventDefault()
    const current = event.target instanceof HTMLButtonElement ? buttons.indexOf(event.target) : -1
    const next = event.key === 'ArrowDown'
      ? (current + 1) % buttons.length
      : (current <= 0 ? buttons.length : current) - 1
    buttons[next].focus()
  }
  const removeIssue = (issueId: number) => {
    setEntries((current) => normalizePositions(current.filter((entry) => entry.issue_id !== issueId)))
    setMessage(null)
  }
  const moveIssue = (index: number, delta: -1 | 1) => {
    const target = index + delta
    if (target < 0 || target >= entries.length) return
    setEntries((current) => {
      const next = [...current]
      ;[next[index], next[target]] = [next[target], next[index]]
      return normalizePositions(next)
    })
    setMessage(null)
  }
  const moveIssueToPosition = (index: number, issueId: number) => {
    const position = Number(moveDestinations[issueId])
    if (!Number.isSafeInteger(position) || position < 1 || position > entries.length) return
    const target = position - 1
    if (index === target) return
    setEntries((current) => {
      const next = [...current]
      const [moved] = next.splice(index, 1)
      if (!moved) return current
      next.splice(target, 0, moved)
      return normalizePositions(next)
    })
    setEntrySearch('')
    setEntryPage(Math.floor(target / ENTRY_PAGE_SIZE))
    focusListStart()
    setExpandedEntryOptions(null)
    setMessage(null)
  }
  const moveIssueRelativeToIssue = (index: number, issueId: number, placement: 'before' | 'after') => {
    const targetPosition = Number(moveTargets[issueId])
    const result = moveEntryRelativeToEntry(entries, index, targetPosition, placement)
    if (!result) return
    setEntries(result.entries)
    setEntrySearch('')
    setEntryPage(Math.floor(result.finalIndex / ENTRY_PAGE_SIZE))
    focusListStart()
    setExpandedEntryOptions(null)
    setMessage(null)
  }
  const jumpToPosition = () => {
    const position = Number(jumpPosition)
    if (!Number.isSafeInteger(position) || position < 1 || position > entries.length) return
    const index = position - 1
    if (!entries[index]) return
    // Skipped entries are hidden (#6735): land on the first visible entry at or
    // after the saved position, else the last visible entry.
    let landingIndex = entries.findIndex((entry, i) => i >= index && !entry.skipped)
    if (landingIndex < 0) landingIndex = entries.reduce((last, entry, i) => (!entry.skipped ? i : last), -1)
    if (landingIndex < 0) return
    revealPosition(entries[landingIndex]!.issue_id, landingIndex)
  }
  const updateGate = (issueId: number, gate: ReadingListGate) => {
    setEntries((current) =>
      current.map((entry) => (entry.issue_id === issueId ? { ...entry, gate } : entry)),
    )
    setMessage(null)
  }
  const toggleSkipped = (issueId: number) => {
    setEntries((current) =>
      current.map((entry) =>
        entry.issue_id === issueId ? { ...entry, skipped: !entry.skipped } : entry,
      ),
    )
    setMessage(null)
  }
  const restoreEntry = (issueId: number) => {
    setEntries((current) => current.map((entry) => entry.issue_id === issueId ? { ...entry, skipped: false } : entry))
    setMessage(null)
  }
  /**
   * Apply one include/exclude decision to every entry in a series.
   *
   * @param threadId - Durable series identity the reader toggled.
   * @param skipped - True skips the whole series in this list; false restores it.
   */
  const setSeriesSkipped = (threadId: number, skipped: boolean) => {
    setEntries((current) =>
      current.map((entry) =>
        entry.thread_id === threadId ? { ...entry, skipped } : entry,
      ),
    )
    setMessage(null)
  }
  const toggleCheckpoint = (issueId: number) => {
    setEntries((current) =>
      current.map((entry) =>
        entry.issue_id === issueId ? { ...entry, is_checkpoint: !entry.is_checkpoint } : entry,
      ),
    )
    setMessage(null)
  }
  const chooseList = (value: string) => {
    const next = value ? Number(value) : null
    if (next === selectedId) return
    if (onListSelected) {
      if (next !== null) onListSelected(next)
      return
    }
    if (lockListSelection) return
    createMutation.reset()
    // Saving can fail with a structured preview/cycle error tied to the list that
    // was submitted; switching lists must not carry that feedback onto another list.
    saveMutation.reset()
    deleteMutation.reset()
    setMessage(null)
    setConfirmDeleteOpen(false)
    setReplaceOpen(false)
    setCblSource(null)
    setCblSubmittedQuery('')
    setCblQuery('')
    setReplaceError(null)
    setUndoConfirmation(null)
    setUndoList(null)
    setUndoBaseline(null)
    if (selectedId !== null) setReplacementUndoSnapshot(queryClient, selectedId, null)
    setReplacementUndo(null)
    setSelectedId(next)
    setEntrySearch('')
    setEntryPage(0)
    setJumpPosition('')
    setExpandedEntryOptions(null)
    setMoveDestinations({})
  }
  const exportList = async () => {
    if (!selectedId || !persisted || dirty || disabled || isPending) return
    setExportError(null)
    let url: string | null = null
    let anchor: HTMLAnchorElement | null = null
    try {
      const xml = await customCBLApi.exportXml(selectedId)
      const blob = new Blob([xml], { type: 'application/xml' })
      url = URL.createObjectURL(blob)
      anchor = document.createElement('a')
      anchor.href = url
      anchor.download = `${persisted.name.replace(/[^a-z0-9]+/gi, '-').replace(/^-|-$/g, '') || 'custom-reading-list'}.cbl`
      document.body.appendChild(anchor)
      anchor.click()
    } catch (caught) {
      setExportError(caught instanceof Error ? caught : new Error('Custom CBL export failed.'))
    } finally {
      anchor?.remove()
      if (url) URL.revokeObjectURL(url)
    }
  }

  // Save outcomes belong to the persistent save bar, beside the control that triggered them (#6924).
  const saveBarError = cycleError ?? staleWriteError
    ?? (confirmationChanges === null && saveMutation.error ? messageFor(saveMutation.error, 'Custom CBL operation failed.') : null)
  const refreshLatestList = () => {
    // The reader moved on to Refresh: a page change's pending focus must not pull focus off the save bar (#6925).
    pendingNavigationFocusRef.current = null
    const viewport = captureEditorViewport(currentPage)
    void detailQuery.refetch().then((result) => {
      if (result.isSuccess) {
        reseedRef.current = { kind: 'refresh', viewport }
        saveMutation.reset()
        setLoadedListId(null)
      }
    })
  }
  const error =
    exportError ??
    (createCycleError ? null : createMutation.error) ??
    deleteMutation.error ??
    detailQuery.error ??
    listsQuery.error
  const errorText = error ? messageFor(error, 'Custom CBL operation failed.') : null
  const warnings = persisted?.warnings ?? []
  const replacement = useMemo(
    () =>
      persisted && cblPreviewQuery.data
        ? buildReplacementModel(persisted, cblPreviewQuery.data)
        : null,
    [persisted, cblPreviewQuery.data],
  )

  const searchCblSources = (event: FormEvent) => {
    event.preventDefault()
    if (disabled || isPending) return
    setCblSubmittedQuery(cblQuery.trim())
    setCblSource(null)
    setReplaceError(null)
  }
  const chooseCblSource = (source: CBLSourceListDiscoveryItem) => {
    if (disabled || isPending) return
    const reload = cblSource?.id === source.id
    setCblSource(source)
    setReplaceError(null)
    if (reload) {
      void cblPreviewQuery.refetch()
      void replacementPreview.refetch()
    }
  }
  const closeReplaceReview = () => {
    if (replaceMutation.isPending) return
    setReplaceOpen(false)
    setCblSource(null)
    setCblSubmittedQuery('')
    setCblQuery('')
    setReplaceError(null)
  }
  const undoReplacement = () => {
    if (isPending) return
    if (replacementUndo) {
      undoReplacementMutation.mutate({ snapshot: replacementUndo })
      return
    }
    if (undoPayload) undoReplacementMutation.mutate({ payload: undoPayload, confirmed: null })
  }
  const confirmUndoReplacement = () => {
    const changes = undoConfirmation
    if (!undoPayload || !changes || undoReplacementMutation.isPending) return
    setUndoConfirmation(null)
    undoReplacementMutation.mutate({ payload: undoPayload, confirmed: changes })
  }

  return (
    <>
    <section className="rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3" aria-labelledby="custom-cbl-heading">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 id="custom-cbl-heading" ref={customCBLHeadingRef} tabIndex={-1} className="text-sm font-black text-[var(--theme-text-primary)]">Custom CBLs</h3>
          <p className="mt-1 text-xs text-[var(--theme-text-muted)]">Build one personal list of real comics, choose strict, loose, or any-order reading, and add optional waits.</p>
        </div>
        <button type="button" onClick={() => setOpen((value) => !value)} disabled={disabled || isPending} className="min-h-10 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50" aria-expanded={open}>
          {open ? 'Close custom CBLs' : 'Create or edit custom CBL'}
        </button>
      </div>

      {open && (
        <div className="mt-4 space-y-4 border-t border-[var(--theme-border)] pt-4">
          <form onSubmit={create} className="flex flex-col gap-2 sm:flex-row">
            <input aria-label="New custom CBL name" value={newName} onChange={(event) => setNewName(event.target.value)} placeholder="New custom CBL name" maxLength={200} disabled={disabled || isPending} className="min-h-11 flex-1 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm text-[var(--theme-text-primary)] disabled:opacity-50" />
            <button type="submit" disabled={!newName.trim() || disabled || isPending} className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] disabled:opacity-50">Create</button>
          </form>

          <label className="block text-sm font-medium text-[var(--theme-text-primary)]">
            Default for new lists
            <select
              aria-label="Default for new lists"
              value={preferredDefaultMode ?? DEFAULT_MODE}
              onChange={(event) => {
                const next = event.target.value
                if (next === 'strict' || next === 'loose' || next === 'unordered') savePreferredDefaultMode(next)
              }}
              className="mt-1 min-h-11 w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm text-[var(--theme-text-primary)]"
            >
              <option value="strict">Strict</option>
              <option value="loose">Loose</option>
              <option value="unordered">Any order</option>
            </select>
            <span className="mt-1 block text-xs font-normal text-[var(--theme-text-muted)]">Lists you create or adopt start in this order. Existing lists keep their own mode.</span>
          </label>

          {(listsQuery.data?.length ?? 0) > 0 && (
            <label className="block text-sm font-medium text-[var(--theme-text-primary)]">
              Custom CBL
              <select
                aria-label="Custom CBL"
                value={selectedId ?? ''}
                onChange={(event) => chooseList(event.target.value)}
                disabled={disabled || isPending || (lockListSelection && !onListSelected)}
                className="mt-1 min-h-11 w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm text-[var(--theme-text-primary)] disabled:opacity-50"
              >
                {!lockListSelection && <option value="">Choose a custom CBL</option>}
                {(listsQuery.data ?? []).map((list) => <option key={list.id} value={list.id}>{list.name} · {list.issue_count} issues · {list.mode}{onListSelected ? ` · #${list.id}` : ''}</option>)}
              </select>
            </label>
          )}

          {shared.summary && detailQuery.data && <SharedEditor key={shared.summary.id} shared={shared} list={detailQuery.data} disabled={disabled} />}
          {selectedId != null && !shared.summary && !dirty && <SharedDefinitionCheck lookup={sharedLookup} disabled={disabled || isPending} />}
          {shared.summary && <button type="button" className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3" disabled={disabled || isPending || !detailQuery.data?.entries.length} onClick={() => void exportList()}>Export .cbl (mapped issues)</button>}
          {selectedId && persisted && !shared.summary && !shared.pending && (
            <div className="space-y-4 rounded-xl border border-[var(--theme-border)] p-3">
              {selectedId != null && (entries.length > 0 || persisted) && (
                <ReadingListPositionSummary
                  entries={entries}
                  savedEntries={savedReader.data?.entries}
                  eligibilityPending={savedReader.isPending}
                  name={name || persisted?.name || ''}
                  dirty={dirty}
                  onResume={returnToProgress}
                />
              )}

              <div className="grid gap-3 sm:grid-cols-2">
                <label className="text-sm font-medium text-[var(--theme-text-primary)]">Name<input value={name} onChange={(event) => setName(event.target.value)} maxLength={200} disabled={disabled || isPending} className="mt-1 min-h-11 w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm normal-case tracking-normal text-[var(--theme-text-primary)] disabled:opacity-50" /></label>
                <label className="text-sm font-medium text-[var(--theme-text-primary)]">Description<input value={description} onChange={(event) => setDescription(event.target.value)} maxLength={2000} disabled={disabled || isPending} className="mt-1 min-h-11 w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm normal-case tracking-normal text-[var(--theme-text-primary)] disabled:opacity-50" /></label>
              </div>

              <fieldset disabled={disabled || isPending} className="rounded-xl border border-[var(--theme-border)] p-3">
                <legend className="px-1 text-sm font-medium text-[var(--theme-text-primary)]">List mode</legend>
                <div className="grid gap-3 sm:grid-cols-3">
                  <label className="flex items-start gap-2 text-sm text-[var(--theme-text-primary)]">
                    <input type="radio" name="custom-cbl-mode" value="strict" checked={mode === 'strict'} onChange={() => setMode('strict')} className="mt-1 h-4 w-4" />
                    <span>
                      <span className="font-bold">Strict</span>
                      <span className="block text-xs text-[var(--theme-text-muted)]">Every unread entry waits for all earlier entries, so only this list's first unread issue is available.</span>
                    </span>
                  </label>
                  <label className="flex items-start gap-2 text-sm text-[var(--theme-text-primary)]">
                    <input type="radio" name="custom-cbl-mode" value="loose" checked={mode === 'loose'} onChange={() => setMode('loose')} className="mt-1 h-4 w-4" />
                    <span>
                      <span className="font-bold">Loose</span>
                      <span className="block text-xs text-[var(--theme-text-muted)]">Each series can move on its own in series order. Only the waits you add block an issue.</span>
                    </span>
                  </label>
                  <label className="flex items-start gap-2 text-sm text-[var(--theme-text-primary)]">
                    <input type="radio" name="custom-cbl-mode" value="unordered" checked={mode === 'unordered'} onChange={() => setMode('unordered')} className="mt-1 h-4 w-4" />
                    <span>
                      <span className="font-bold">Any order</span>
                      <span className="block text-xs text-[var(--theme-text-muted)]">A collection, not a sequence. Issues can be read in any order unless an explicit wait, prerequisite, exclusion, or release date applies.</span>
                    </span>
                  </label>
                </div>
                {mode === 'strict' && (
                  <p className="mt-2 text-xs text-[var(--theme-text-muted)]">Strict lists warn when you leave out unread issues from a series you placed here; saving does not silently gate the omitted issues.</p>
                )}
                {mode === 'unordered' && (
                  <p className="mt-2 text-xs text-[var(--theme-text-muted)]">Any order does not add list position or series-order waits. Explicit waits and reader prerequisites still apply.</p>
                )}
                {(mode === 'loose' || mode === 'unordered') && persisted && (persisted.mode ?? DEFAULT_MODE) === 'strict' && <p className="mt-2 text-xs font-bold text-[var(--theme-warning)]">Changing away from strict order removes continuity waits that keep spoilers behind earlier issues. Saving asks you to confirm every removed wait.</p>}
              </fieldset>

              <ReadingListOrderCorrection
                key={persisted.id}
                list={persisted}
                disabled={disabled || isPending || dirty}
                onCorrected={(saved) => {
                  setDraftBaseline(saved)
                  setName(saved.name)
                  setDescription(saved.description ?? '')
                  setMode(saved.mode ?? DEFAULT_MODE)
                  setEntries(normalizePositions(saved.entries))
                  setUndoList(persisted)
                  setUndoBaseline(saved.updated_at)
                  setMessage('Reading order corrected and saved.')
                }}
              />

              <form onSubmit={search} className="flex flex-col gap-2 sm:flex-row">
                <input ref={issueSearchInput} onKeyDown={(event) => focusSearchResult(event, true)} aria-describedby="custom-cbl-search-help" aria-label="Search issues for custom CBL" value={issueQuery} onChange={(event) => setIssueQuery(event.target.value)} placeholder="Search your issues, e.g. All-Star Comics" maxLength={200} disabled={disabled || isPending} className="min-h-11 flex-1 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm text-[var(--theme-text-primary)] disabled:opacity-50" />
                <button type="submit" disabled={!issueQuery.trim() || disabled || isPending || issueSearchQuery.isFetching} className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50">{issueSearchQuery.isFetching ? 'Searching…' : 'Find issues'}</button>
              </form>

              <p id="custom-cbl-search-help" className="text-xs text-[var(--theme-text-muted)]">Find issues, then use the arrow keys to choose a result and Enter to add it. Escape returns to search.</p>
              {insertAt && entries[insertAt.index] && (
                <div className="flex flex-wrap items-center gap-2 rounded-xl border border-[var(--theme-continuity-accent)]/50 px-3 py-2 text-xs text-[var(--theme-text-primary)]">
                  <span>Next added issue will be inserted {insertAt.position} position {insertAt.index + 1} ({entries[insertAt.index]?.series_name} #{entries[insertAt.index]?.issue_number}).</span>
                  <button type="button" onClick={() => setInsertAt(null)} className="min-h-9 rounded-lg border border-[var(--theme-border)] px-2 font-semibold">Cancel insert point</button>
                </div>
              )}

              {searchResults.length > 0 && (
                <div ref={issueSearchResults} className="max-h-56 space-y-1 overflow-y-auto rounded-xl border border-[var(--theme-border)] p-2" aria-label="Custom CBL issue search results">
                  {searchResults.map((candidate) => (
                    <button key={candidate.issue_id} onKeyDown={(event) => focusSearchResult(event)} type="button" onClick={() => addIssue(candidate)} disabled={disabled || isPending} aria-label={`${candidate.series_name} #${candidate.issue_number} Series ID ${candidate.thread_id} Add`} className="flex min-h-10 w-full items-center justify-between gap-3 rounded-lg px-2 text-left text-sm text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] disabled:opacity-50">
                      <ComicIssueCover
                        coverImageUrl={candidate.cover_image_url ?? searchResultCardsById.get(candidate.issue_id)?.cover_image_url ?? null}
                        issueId={candidate.issue_id}
                        threadTitle={candidate.series_name}
                        issueNumber={candidate.issue_number}
                        variant="compact"
                        imageClassName="h-full w-full object-cover"
                        altText=""
                      />
                      <span className="min-w-0 flex-1">{candidate.series_name} #{candidate.issue_number}<span className="ml-2 text-xs text-[var(--theme-text-dim)]">Series ID {candidate.thread_id}</span></span><span className="text-xs text-[var(--theme-text-dim)]">Add</span>
                    </button>
                  ))}
                </div>
              )}

              {entries.length > 0 && (
                <div ref={listNavigationRef} tabIndex={-1} className="surface-panel scroll-mt-4 space-y-3 p-3" aria-label="Reading List navigation">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <h4 className="text-sm font-bold text-[var(--theme-text-primary)]">Ordered issues ({entries.length - skippedCount} of {entries.length})</h4>
                    {nextUnreadIssueId && progressIssue && (
                      <button type="button" onClick={returnToProgress} className="min-h-11 rounded-lg border border-[var(--theme-continuity-accent)] px-3 text-sm font-semibold text-[var(--theme-continuity-accent)]">
                        Go to next unread · #{progressIndex + 1}
                      </button>
                    )}
                    <p className="text-xs text-[var(--theme-text-muted)]">Changes are saved with the list.</p>
                  </div>
                  <p className="text-xs text-[var(--theme-text-muted)]" aria-live="polite">
                    {nextUnreadIssueId && progressIssue
                      ? `Current position: next unread is #${progressIndex + 1} · ${progressIssue.series_name} #${progressIssue.issue_number} (${progressIssue.status}).`
                      : 'Current position: all issues in this list are read or skipped.'}
                  </p>
                  {skippedCount > 0 && <p className="text-xs text-[var(--theme-text-muted)]">{skippedCount} skipped {skippedCount === 1 ? 'issue is' : 'issues are'} hidden. Positions keep their saved numbering and order.</p>}
                  <ReadingListEntryFinder
                    search={entrySearch}
                    onSearchChange={(value) => { setEntrySearch(value); setEntryPage(0) }}
                    jumpPosition={jumpPosition}
                    onJumpPositionChange={setJumpPosition}
                    onJump={jumpToPosition}
                    entryCount={entries.length}
                    matchedCount={matchedEntries.length}
                    skippedCount={skippedCount}
                    currentPage={currentPage}
                    pageCount={pageCount}
                    onPage={goToPage}
                  />
                </div>
              )}

              <ReadingListSeriesSkipControls
                entries={entries}
                disabled={disabled || isPending}
                onSeriesSkipChange={setSeriesSkipped}
              />
              <ReadingListSkippedManager
                entries={entries}
                disabled={disabled || isPending}
                onRestoreSeries={(threadId) => setSeriesSkipped(threadId, false)}
                onRestoreEntry={restoreEntry}
              />

              <ol className="space-y-2" aria-label="Custom CBL ordered issues">
                {visibleEntries.map(({ entry, index }) => (
                  <ReadingListEntryCard
                    key={entry.issue_id}
                    entry={entry}
                    card={cardsByIssue.get(entry.issue_id)}
                    index={index}
                    entryCount={entries.length}
                    isNextUnread={entry.issue_id === nextUnreadIssueId}
                    cardRef={(el) => {
                      if (el === null) entryElementsRef.current.delete(entry.issue_id)
                      else entryElementsRef.current.set(entry.issue_id, el)
                    }}
                    mode={mode}
                    savedWait={positionWaitText(savedRows.get(entry.issue_id))}
                    expanded={expandedEntryOptions === entry.issue_id}
                    moveDestination={moveDestinations[entry.issue_id] ?? ''}
                    moveTarget={moveTargets[entry.issue_id] ?? ''}
                    insertActive={insertAt?.index === index ? insertAt.position : null}
                    disabled={disabled || isPending}
                    onCheckpoint={() => toggleCheckpoint(entry.issue_id)}
                    onMoveEarlier={() => moveIssue(index, -1)}
                    onMoveLater={() => moveIssue(index, 1)}
                    onRemove={() => removeIssue(entry.issue_id)}
                    onToggleOptions={() => setExpandedEntryOptions((current) => current === entry.issue_id ? null : entry.issue_id)}
                    onGate={(gate) => updateGate(entry.issue_id, gate)}
                    onSkip={() => toggleSkipped(entry.issue_id)}
                    onDestinationChange={(value) => setMoveDestinations((current) => ({ ...current, [entry.issue_id]: value }))}
                    onMoveToPosition={() => moveIssueToPosition(index, entry.issue_id)}
                    onMoveTargetChange={(value) => setMoveTargets((current) => ({ ...current, [entry.issue_id]: value }))}
                    onMoveBeforeIssue={() => moveIssueRelativeToIssue(index, entry.issue_id, 'before')}
                    onMoveAfterIssue={() => moveIssueRelativeToIssue(index, entry.issue_id, 'after')}
                    onInsertBefore={() => { setInsertAt({ index, position: 'before' }); issueSearchInput.current?.focus() }}
                    onInsertAfter={() => { setInsertAt({ index, position: 'after' }); issueSearchInput.current?.focus() }}
                    onIssueMutated={reconcileDirectIssueStatus}
                    onStopReading={stopReading.start}
                  />
                ))}
              </ol>
              {matchedEntries.length === 0 && entries.length > 0 && (
                entrySearch
                  ? <p className="text-sm text-[var(--theme-text-muted)]">No active issues match this search. Clear the search to see the remaining list; skipped issues stay hidden.</p>
                  : <p className="text-sm text-[var(--theme-text-muted)]">All {entries.length} entries are skipped. Restore them from &quot;Manage skipped issues&quot; above.</p>
              )}
              {matchedEntries.length > ENTRY_PAGE_SIZE && (
                <div className="flex items-center justify-between gap-3">
                  <button type="button" onClick={() => goToPage(currentPage - 1)} disabled={currentPage === 0} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm disabled:opacity-40">Previous 30</button>
                  <button type="button" onClick={() => goToPage(currentPage + 1)} disabled={currentPage >= pageCount - 1} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm disabled:opacity-40">Next 30</button>
                </div>
              )}
              {entries.length === 0 && <p className="text-sm text-[var(--theme-text-muted)]">This custom CBL is empty. Search for issues above to build it.</p>}
              <p className="text-xs text-[var(--theme-text-muted)]">Skipping an issue hides it from this list only: it keeps its saved place, reading history and ratings, stays in your collection and other lists, and is distinct from a global queue exclusion. Skipped issues never need a per-issue Remove; restore them from “Manage skipped issues” above. Use your collection exclusions to remove a comic everywhere.</p>

              <button
                type="button"
                onClick={() => {
                  const nextOpen = !readerOpen
                  const nextParams = new URLSearchParams(searchParams)
                  if (nextOpen) nextParams.set('view', 'reader')
                  else nextParams.delete('view')
                  setSearchParams(nextParams, { replace: true })
                }}
                aria-expanded={readerOpen}
                className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-semibold text-[var(--theme-text-primary)]"
              >
                {readerOpen ? 'Close list reader' : 'Read this list'}
              </button>
              {readerOpen && selectedId && (
                <ReadingListReader
                  key={selectedId}
                  listId={selectedId}
                  backTo={`/reading-lists/${selectedId}`}
                  recoveryEnabled
                />
              )}

              <div className="space-y-3 rounded-xl border border-[var(--theme-border)] p-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <h4 className="text-sm font-bold text-[var(--theme-text-primary)]">Replace using CBL</h4>
                    <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
                      Choose a global CBL, review exact before/after Issue IDs, then replace only this Reading List.
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      if (replaceOpen) closeReplaceReview()
                      else setReplaceOpen(true)
                    }}
                    aria-expanded={replaceOpen}
                    disabled={disabled || isPending || dirty}
                    className="min-h-10 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                  >
                    {replaceOpen ? 'Close replacement review' : 'Replace using CBL'}
                  </button>
                </div>

                {dirty && (
                  <p className="text-xs text-[var(--theme-warning)]">
                    Save or discard your unsaved edits before reviewing a replacement.
                  </p>
                )}

                {replaceOpen && (
                  <div className="space-y-3 border-t border-[var(--theme-border)] pt-3">
                    <form onSubmit={searchCblSources} className="flex flex-col gap-2 sm:flex-row">
                      <input
                        aria-label="Search global CBL sources"
                        value={cblQuery}
                        onChange={(event) => setCblQuery(event.target.value)}
                        placeholder="Search global CBL sources"
                        maxLength={200}
                        disabled={disabled || isPending}
                        className="min-h-11 flex-1 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm text-[var(--theme-text-primary)] disabled:opacity-50"
                      />
                      <button
                        type="submit"
                        disabled={!cblQuery.trim() || disabled || isPending || cblSourcesQuery.isFetching}
                        className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                      >
                        {cblSourcesQuery.isFetching ? 'Searching…' : 'Find CBLs'}
                      </button>
                    </form>

                    {cblSourcesQuery.isError && (
                      <div className="space-y-2 rounded-xl border border-[var(--theme-border)] p-3">
                        <p role="alert" className="text-sm text-[var(--theme-danger)]">
                          {messageFor(cblSourcesQuery.error, 'Unable to search global CBL sources.')}
                        </p>
                        <button
                          type="button"
                          onClick={() => void cblSourcesQuery.refetch()}
                          disabled={disabled || isPending}
                          className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                        >
                          Retry source search
                        </button>
                      </div>
                    )}

                    {cblSourcesQuery.isSuccess && !cblSourcesQuery.isFetching && cblSourcesQuery.data.length === 0 && (
                      <p role="status" className="text-sm text-[var(--theme-text-muted)]">
                        No active global CBL sources match &ldquo;{cblSubmittedQuery}&rdquo;.
                      </p>
                    )}

                    {(cblSourcesQuery.data?.length ?? 0) > 0 && (
                      <div className="grid gap-2" aria-label="Global CBL source candidates">
                        {(cblSourcesQuery.data ?? []).map((source) => (
                          <button
                            key={source.id}
                            type="button"
                            onClick={() => chooseCblSource(source)}
                            disabled={disabled || isPending}
                            className={`rounded-xl border p-3 text-left disabled:opacity-50 ${
                              cblSource?.id === source.id
                                ? 'border-[var(--theme-continuity-accent)]'
                                : 'border-[var(--theme-border)]'
                            } hover:bg-[var(--theme-bg-hover)]`}
                          >
                            <span className="block text-sm font-bold text-[var(--theme-text-primary)]">
                              {source.name || source.source_path}
                            </span>
                            <span className="mt-1 block text-xs text-[var(--theme-text-dim)]">
                              {source.declared_issue_count !== null
                                ? `${source.declared_issue_count} source entries`
                                : 'Source entries unavailable'}
                            </span>
                          </button>
                        ))}
                      </div>
                    )}

                    {cblSource && (cblPreviewQuery.isPending || replacementPreview.isPending) && (
                      <p role="status" className="text-sm text-[var(--theme-text-muted)]">
                        Reconciling the chosen CBL against this list…
                      </p>
                    )}

                    {cblSource && (cblPreviewQuery.isError || replacementPreview.isError) && (
                      <div className="space-y-2 rounded-xl border border-[var(--theme-border)] p-3">
                        <p role="alert" className="text-sm text-[var(--theme-danger)]">
                          {describeReplacementError(cblPreviewQuery.error ?? replacementPreview.error, 'Unable to preview the chosen CBL source.')}
                        </p>
                        <button
                          type="button"
                          onClick={() => {
                            void cblPreviewQuery.refetch()
                            void replacementPreview.refetch()
                          }}
                          disabled={disabled || isPending}
                          className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                        >
                          Retry preview
                        </button>
                      </div>
                    )}

                    {replacement && cblSource && replacementPreview.data && (
                      <CblReplaceReviewPanel
                        key={`${cblSource.id}-${replacement.after.map((entry) => entry.comicId).join(',')}`}
                        listName={persisted.name}
                        listId={persisted.id}
                        mode={mode}
                        before={replacement.before}
                        after={replacement.after}
                        unresolvedCount={replacement.unresolvedCount}
                        onConfirmWithIntent={(intent) => {
                          if (!replacementPreview.data) return
                          setReplaceError(null)
                          replaceMutation.mutate({
                            list: persisted,
                            preview: replacementPreview.data,
                            sourceListId: cblSource.id,
                            sourceLabel: cblSource.name || cblSource.source_path,
                            intent,
                            reviewedEntries: replacement.after,
                          })
                        }}
                        onCancel={closeReplaceReview}
                        onUndo={undoPayload || replacementUndo ? undoReplacement : undefined}
                      />
                    )}

                    {replaceError && (
                      <p role="alert" className="text-sm text-[var(--theme-danger)]">{replaceError}</p>
                    )}
                  </div>
                )}

                {(undoPayload || replacementUndo) && !replaceOpen && (
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      onClick={undoReplacement}
                      disabled={disabled || isPending || dirty}
                      className="min-h-10 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                    >
                      {undoReplacementMutation.isPending ? 'Undoing…' : 'Undo last save'}
                    </button>
                    <span className="text-xs text-[var(--theme-text-muted)]">
                      Restores the previous saved list state; read history and ratings stay.
                    </span>
                  </div>
                )}
                {replaceError && !replaceOpen && (
                  <p role="alert" className="text-sm text-[var(--theme-danger)]">{replaceError}</p>
                )}
              </div>
              {semanticPreview && semanticPreview.totalChanged > 0 && <CustomCBLChangePreview preview={semanticPreview} />}
              <div className="flex flex-wrap gap-2">
                <button type="button" onClick={() => void exportList()} disabled={dirty || entries.length === 0 || disabled || isPending} className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50">Export .cbl</button>
                <button type="button" onClick={() => { deleteMutation.reset(); deleteReturnFocusRef.current = null; setConfirmDeleteOpen(true) }} disabled={disabled || isPending} className="min-h-11 rounded-xl border border-[var(--theme-danger)] px-4 text-sm font-bold text-[var(--theme-danger)] disabled:opacity-50">Delete</button>
              </div>
              {dirty && <p className="text-xs text-[var(--theme-warning)]">Save this custom CBL before applying or exporting it.</p>}
              <ReadingListSaveBar
                dirty={dirty} name={name} saving={saveMutation.isPending}
                saveFailed={saveMutation.isError} saved={saveMutation.isSuccess} confirming={confirmationChanges !== null}
                error={saveBarError} onRefresh={staleWriteError ? refreshLatestList : undefined}
                disabled={disabled || isPending} onSave={() => saveDraft(null)} onDiscard={discardDraft}
              />
            </div>
          )}

          {warnings.length > 0 && (
            <div className="rounded-xl border border-[var(--theme-warning)]/60 p-3" aria-live="polite">
              <p className="text-base font-bold text-[var(--theme-warning)]">Coverage warnings</p>
              <ul className="mt-1 list-disc space-y-1 pl-4 text-xs text-[var(--theme-text-muted)]" aria-label="Strict list coverage warnings">
                {warnings.map((warning) => <li key={warning}>{warning}</li>)}
              </ul>
            </div>
          )}
          {createCycleError && (
            <div role="alert" className="space-y-2 text-sm text-[var(--theme-error)]">
              <p>{createCycleError}</p>
              {cycleEditorLinks.size > 0 && (
                <ul className="space-y-1">
                  {[...cycleEditorLinks].map(([threadId, issueName]) => (<li key={threadId}><Link className="text-[var(--theme-continuity-accent)] underline" to={`/thread/${threadId}?prerequisites=1`}>Review prerequisites for {issueName}</Link></li>))}
                </ul>
              )}
            </div>
          )}
          {message && <p role="status" className="text-sm text-[var(--theme-success)]">{message}</p>}
          {errorText && <p role="alert" className="text-sm text-[var(--theme-error)]">{errorText}</p>}
        </div>
      )}

      <ConfirmDialog
        isOpen={confirmDeleteOpen && Boolean(persisted)}
        title="Delete custom CBL"
        isPending={deleteMutation.isPending}
        error={deleteMutation.error ? messageFor(deleteMutation.error, 'Unable to delete this Reading List.') : null}
        confirmLabel="Delete custom CBL"
        pendingLabel="Deleting…"
        onConfirm={() => { if (selectedId) deleteMutation.mutate(selectedId) }}
        onCancel={() => { if (!deleteMutation.isPending) { deleteMutation.reset() } setConfirmDeleteOpen(false) }}
        returnFocusRef={deleteReturnFocusRef}
        testId="delete-custom-cbl-dialog"
      >
        <p className="text-sm text-[var(--theme-text-muted)]">Permanently delete <span className="font-bold text-[var(--theme-text-primary)]">{persisted?.name}</span>?</p>
        <p className="text-sm text-[var(--theme-text-muted)]">This removes the Reading List together with its entries and reading order. Read history and ratings for those comics are not changed.</p>
      </ConfirmDialog>
      <ReadingListWaitConfirmationDialog
        changes={confirmationChanges}
        undoChanges={undoConfirmation}
        entries={entries}
        previousEntries={persisted?.entries ?? []}
        undoList={undoList}
        mode={mode}
        previousMode={persisted?.mode ?? DEFAULT_MODE}
        listName={name.trim() || persisted?.name || 'this Reading List'}
        savePending={saveMutation.isPending}
        undoPending={undoReplacementMutation.isPending}
        onCancelSave={() => saveMutation.reset()}
        onConfirmSave={() => saveDraft(saveErrorDetail?.predecessorChanges ?? null)}
        onCancelUndo={() => setUndoConfirmation(null)}
        onConfirmUndo={confirmUndoReplacement}
      />
    </section>
    {stopReading.dialog}
  </>
  )
}
