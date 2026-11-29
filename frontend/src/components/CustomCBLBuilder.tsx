import { ReadingListReader } from './ReadingListReader'
import { FormEvent, KeyboardEvent, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router-dom'
import { applyCommittedReadingPlan, applyCreatedCustomCBL, applyUpdatedCustomCBL, applyDeletedCustomCBL } from '../query/cacheEffects'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'
import { useReadingListsCrossTabSync } from '../hooks/useReadingListsCrossTabSync'
import { queryKeys } from '../query/queryKeys'
import Modal from './Modal'
import { requestSemanticScroll } from '../scroll/scrollCoordinator'
import {
  customCBLApi, type CustomCBL, type CustomCBLEntry, type CustomCBLIssueSearchResult, type CustomCBLWrite,
  type ReadingListEntryIntent, type ReadingListGate, type ReadingListMode,
  type ReadingListPredecessorChange,
  type ReplacementCommitPayload, type ReplacementEntryIntentPayload, type ReplacementPreviewResponse,
  type ReplacementUndoPayload,
} from '../services/api-custom-cbl'
import type { ContinuityPlan } from '../services/api-continuity-plans'
import type { IssueReadRateResponse } from '../services/issueCardsApi'
import { cblSourcesApi, type CBLSourceListDiscoveryItem } from '../services/api-cbl-sources'
import CblReplaceReviewPanel from './CblReplaceReviewPanel'
import ReadingListEntryCard from './ReadingListEntryCard'
import CustomCBLChangePreview from './CustomCBLChangePreview'
import { ComicIssueCover } from './ComicIssueCard'
import ReadingListSeriesSkipControls from './ReadingListSeriesSkipControls'
import { buildReplacementModel, type SavedReplacementChoices } from '../utils/readingListReplacementModel'
import { getReadingListProgressIndex } from '../utils/readingListProgress'
import {
  parseCommittedSelections,
  parseDecisionMap,
  type CblDecisionMap,
} from '../utils/cblAdoptionOwnership'
import ConfirmDialog from './ConfirmDialog'
import { computeEntryRequirements, decodeCustomCBLError, describeCyclePath, describePredecessorChange } from '../utils/readingListAuthoring'
import {
  buildWritePayload,
  checkpointTargetsFor,
  computeSemanticPreview,
  draftEntry,
  findMatchedEntries,
  reconcileEntryReadStatus,
  messageFor,
  moveEntryRelativeToEntry,
  normalizePositions,
  reconcileEntryTitles,
  sameEntries,
} from './customCBLBuilderHelpers'
interface CustomCBLBuilderProps {
  planId?: number
  initialListId?: number
  /** When true, keep the editor bound to initialListId and prevent switching lists. */
  lockListSelection?: boolean
  /** Open the standalone list chooser even when no list has been selected. */
  initiallyOpen?: boolean
  /** Standalone routes own the selected list ID, including newly created lists. */
  onListSelected?: (listId: number) => void
  disabled?: boolean
  onApplied?: (plan: ContinuityPlan) => void
  onPendingChange?: (pending: boolean) => void
}
const DEFAULT_MODE: ReadingListMode = 'loose'
const DEFAULT_GATE: ReadingListGate = 'none'
const ENTRY_PAGE_SIZE = 30
/** Server-issued snapshot that Undo restores; never a client-side list rewrite. */
interface ReplacementUndoSnapshot {
  listId: number
  snapshotId: number
  expectedUpdatedAt: string
}

/** Stable retry key so a concurrent or retried submit cannot commit twice. */
function newIdempotencyKey(): string {
  const random = globalThis.crypto?.randomUUID?.()
  return random ?? `${Date.now()}-${Math.random().toString(36).slice(2)}`
}

/**
 * Identity of one reviewed replacement preview.
 *
 * The panel's checkboxes and manual-removal consent describe one exact source
 * revision and owned-list version. A refetch that changes those fields must
 * remount the review and cannot be committed with choices made against the old
 * preview, even when the ordered issue IDs are unchanged.
 */
function replacementReviewVersion(preview: ReplacementPreviewResponse | null): string {
  if (!preview) return ''
  const before = preview.before
    .map((entry) => `${entry.issue_id}:${entry.manual === true}:${entry.gate}:${entry.skipped}`)
    .join(',')
  const after = preview.after
    .map((entry) =>
      `${entry.issue_id}:${entry.manual === true}:${entry.saved === true}:${entry.gate}:${entry.skipped}`,
    )
    .join(',')
  return [
    preview.target_list_id,
    preview.source_list_id,
    preview.content_hash,
    preview.revision_sha,
    preview.expected_updated_at,
    before,
    after,
  ].join('|')
}

/** Named owner contract for the reviewed checklist choices sent with a commit. */
interface CommittedReplacementDecisions {
  series_decisions: CblDecisionMap
  entry_decisions: CblDecisionMap
}

/**
 * Reuse the exact checklist choices already committed by the source-linked
 * Add/Update flow so a replacement does not silently reset them. The stored
 * document is decoded at its I/O boundary; no caller sees raw JSON values.
 */
function committedReplacementDecisions(list: CustomCBL | null) {
  const selections = parseCommittedSelections(list?.selections)
  const decisions = {
    series_decisions: parseDecisionMap(selections?.series_decisions),
    entry_decisions: parseDecisionMap(selections?.entry_decisions),
  } satisfies CommittedReplacementDecisions
  return decisions
}

/** Decode the full saved checklist document for the review panel's initial state. */
function savedReplacementChoices(list: CustomCBL | null): SavedReplacementChoices {
  const selections = parseCommittedSelections(list?.selections)
  return {
    entry_decisions: parseDecisionMap(selections?.entry_decisions),
    series_overrides: parseDecisionMap(selections?.series_overrides),
    series_decisions: parseDecisionMap(selections?.series_decisions),
  }
}

/** Explicit reader-facing text for a structured replacement failure. */
function replacementErrorMessage(error: unknown): string {
  const detail = decodeCustomCBLError(error)
  switch (detail.code) {
    case 'reading_list_replacement_stale':
      return 'This Reading List changed after you reviewed it. Reopen the replacement review before saving.'
    case 'cbl_source_revision_stale':
      return 'The chosen CBL source changed after you reviewed it. Reopen the replacement review before saving.'
    case 'manual_entry_removal_requires_confirmation':
      return 'Saved entries would be dropped. Check “Remove saved entries not in this CBL” to confirm.'
    case 'replacement_idempotency_conflict':
      return 'This replacement was already submitted. Reopen the review to see what was saved.'
    case 'replacement_undo_stale':
      return 'Undo is no longer available because this Reading List changed after the replacement. Nothing was changed.'
    case 'reading_list_replacement_not_found':
    case 'replacement_snapshot_not_found':
      return 'No reversible replacement snapshot is available for this Reading List.'
    default:
      return messageFor(error, 'Unable to replace this Reading List from the chosen CBL.')
  }
}
export default function CustomCBLBuilder({
  planId,
  initialListId,
  lockListSelection = false,
  initiallyOpen = false,
  onListSelected,
  disabled = false,
  onApplied,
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
  const currentIssueRef = useRef<HTMLLIElement>(null)
  const currentUnreadIssueRef = useRef<HTMLLIElement>(null)
  const pendingProgressRevealRef = useRef<number | null>(null)
  const pendingUnreadRevealRef = useRef<number | null>(null)
  const [legacyReaderOpen, setLegacyReaderOpen] = useState(false)
  // Canonical List routes use the URL as the source of truth so a recovery link
  // back to this same route actually closes the reader and reveals the editor.
  // The retiring Plan UI has no canonical List route, so it keeps local state.
  const readerOpen = initialListId !== undefined
    ? searchParams.get('view') === 'reader'
    : legacyReaderOpen
  const [open, setOpen] = useState(initiallyOpen || initialListId !== undefined)
  const [selectedId, setSelectedId] = useState<number | null>(initialListId ?? null)
  const [loadedListId, setLoadedListId] = useState<number | null>(null)
  const [draftBaseline, setDraftBaseline] = useState<CustomCBL | null>(null)
  const [newName, setNewName] = useState('')
  const [name, setName] = useState('')
  const [description, setDescription] = useState('')
  const [mode, setMode] = useState<ReadingListMode>(DEFAULT_MODE)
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
  // Commit only against the immutable preview the reader actually reviewed.
  const [reviewedPreview, setReviewedPreview] = useState<ReplacementPreviewResponse | null>(null)
  const [undoSnapshot, setUndoSnapshot] = useState<ReplacementUndoSnapshot | null>(null)
  // A successful write is recorded before its follow-up read. A failed read is
  // presentation-only and gets its own reload path, never a repeated write.
  const [listRefreshError, setListRefreshError] = useState<{
    listId: number
    message: string
  } | null>(null)
  // Pre-existing generic-save Undo remains separate from the server-owned
  // replacement snapshot; its payload is never used as a replacement guard.
  const [genericUndo, setGenericUndo] = useState<{
    payload: CustomCBLWrite
    baseline: string
  } | null>(null)
  const [replaceError, setReplaceError] = useState<string | null>(null)
  // Reused across retries of the same review so a second click or a concurrent
  // submit replays the original commit instead of writing a duplicate list.
  const commitKeyRef = useRef<string | null>(null)
  const undoKeyRef = useRef<string | null>(null)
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
  const cblPreviewQuery = useQuery<ReplacementPreviewResponse>({
    queryKey: queryKeys.customCBLs.replacementPreview(selectedId ?? 0, cblSource?.id ?? 0),
    queryFn: () => {
      if (!selectedId || !cblSource) throw new Error('Choose a Reading List and a CBL source first.')
      const decisions = committedReplacementDecisions(
        draftBaseline?.id === selectedId ? draftBaseline : null,
      )
      return customCBLApi.previewReplacement(selectedId, {
        source_list_id: cblSource.id,
        series_decisions: decisions.series_decisions,
        entry_decisions: decisions.entry_decisions,
      })
    },
    enabled: open && replaceOpen && cblSource !== null && selectedId !== null,
  })
  const livePreview = cblPreviewQuery.data ?? null
  const liveReviewVersion = replacementReviewVersion(livePreview)
  useEffect(() => {
    if (!livePreview) {
      setReviewedPreview(null)
      return
    }
    setReviewedPreview((current) =>
      replacementReviewVersion(current) === liveReviewVersion ? current : livePreview,
    )
  }, [livePreview, liveReviewVersion])
  useEffect(() => {
    const list = detailQuery.data
    if (!list) return
    // Only (re)seed the form when the selected list identity changes. React Query
    // can emit new data for the same list (refetch, cache write, or the second
    // run this effect triggers via setLoadedListId); reseeding then would discard
    // in-progress mode/gate/skip edits before the reader saves them.
    if (list.id === loadedListId) return
    setDraftBaseline(list)
    setName(list.name)
    setDescription(list.description ?? '')
    setMode(list.mode ?? DEFAULT_MODE)
    setEntries(normalizePositions(list.entries))
    setEntrySearch('')
    const progressIndex = getReadingListProgressIndex(list.entries)
    setEntryPage(Math.floor(progressIndex / ENTRY_PAGE_SIZE))
    pendingProgressRevealRef.current = list.entries[progressIndex]?.issue_id ?? null
    const nextUnreadIssueId = list.entries.find(
      (entry) => !entry.skipped && entry.status === 'unread',
    )?.issue_id ?? null
    pendingUnreadRevealRef.current = nextUnreadIssueId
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
    mutationFn: ({ confirmed }: { confirmed: ReadingListPredecessorChange[] | null; undo?: CustomCBLWrite | null }) => {
      if (!selectedId) throw new Error('Choose a custom CBL first.')
      return customCBLApi.update(
        selectedId,
        buildWritePayload(name, description, mode, entries, confirmed, null, persisted?.updated_at ?? null),
      )
    },
    onSuccess: async (saved, variables) => {
      await applyUpdatedCustomCBL(queryClient, saved)
      setDraftBaseline(saved)
      setName(saved.name)
      setDescription(saved.description ?? '')
      setEntries(normalizePositions(saved.entries))
      setMode(saved.mode ?? DEFAULT_MODE)
      setGenericUndo(variables.undo ? { payload: variables.undo, baseline: saved.updated_at } : null)
      setMessage('Custom CBL saved.')
    },
  })
  const deleteMutation = useMutation({
    mutationFn: (listId: number) => customCBLApi.delete(listId),
    onSuccess: async () => {
      // Install the stable target before cache changes so every completion
      // render restores focus to a connected element after the trigger unmounts.
      deleteReturnFocusRef.current = customCBLHeadingRef.current
      if (selectedId) await applyDeletedCustomCBL(queryClient, selectedId)
      saveMutation.reset()
      setGenericUndo(null)
      setConfirmDeleteOpen(false)
      setSelectedId(null)
      setLoadedListId(null)
      setName('')
      setDescription('')
      setMode(DEFAULT_MODE)
      setEntries([])
      setMessage('Custom CBL deleted.')
    },
  })
  const applyMutation = useMutation({
    mutationFn: () => {
      if (!selectedId) throw new Error('Choose a custom CBL first.')
      if (!planId) throw new Error('Choose a Reading Plan before applying this list.')
      return customCBLApi.apply(selectedId, planId)
    },
    onSuccess: async (result) => {
      // The response already contains the authoritative committed plan. Let the
      // editor adopt it before waiting for unrelated dependent-query refreshes.
      onApplied?.(result)
      await applyCommittedReadingPlan(queryClient, result)
      const added = result.added_issue_ids.length
      const skipped = result.skipped_existing_issue_ids.length
      setMessage(`Applied to Reading Plan: ${added} added${skipped ? `, ${skipped} already present` : ''}.`)
    },
  })
  /**
   * Adopt the authoritative list state after a replacement or an Undo.
   *
   * The transactional endpoints return ids and a version token, not a full
   * list, so the editor re-reads the exact owned list instead of reconstructing
   * membership from local state.
   */
  const adoptCommittedList = useCallback(async (listId: number) => {
    const fresh = await customCBLApi.get(listId)
    await applyUpdatedCustomCBL(queryClient, fresh)
    setDraftBaseline(fresh)
    setName(fresh.name)
    setDescription(fresh.description ?? '')
    setEntries(normalizePositions(fresh.entries))
    setMode(fresh.mode ?? DEFAULT_MODE)
    setLoadedListId(fresh.id)
    return fresh
  }, [queryClient])
  const refreshCommittedList = useCallback(async (listId: number) => {
    try {
      await adoptCommittedList(listId)
      setListRefreshError(null)
    } catch {
      // The write already succeeded; keep its outcome and retry only the read.
      setListRefreshError({
        listId,
        message: 'The latest Reading List state could not be reloaded. Retry to refresh it; the saved write and its Undo are unchanged.',
      })
    }
  }, [adoptCommittedList])
  const replaceMutation = useMutation({
    mutationFn: async ({
      issueIds: selectedIssueIds,
      confirmManualRemovals,
    }: {
      issueIds: number[]
      confirmManualRemovals?: boolean
    }) => {
      const preview = reviewedPreview
      if (!selectedId || !preview || preview.target_list_id !== selectedId) {
        throw new Error('Choose a Reading List and a CBL source first.')
      }
      if (replacementReviewVersion(preview) !== liveReviewVersion) {
        throw new Error('This replacement review changed. Review it again before confirming.')
      }
      setListRefreshError(null)
      const selected = new Set(selectedIssueIds)
      const entryIntents: Record<string, ReplacementEntryIntentPayload> = {}
      for (const entry of preview.after) {
        if (!selected.has(entry.issue_id)) continue
        entryIntents[String(entry.issue_id)] = {
          gate: entry.gate,
          skipped: entry.skipped,
          is_checkpoint: entry.is_checkpoint,
          checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids,
        }
      }
      // Carry the source-linked Add/Update choices forward, then apply the
      // exact per-occurrence outcome of this review by stable cbl_entry_id.
      const decisions = committedReplacementDecisions(
        draftBaseline?.id === selectedId ? draftBaseline : null,
      )
      const entryDecisions = { ...decisions.entry_decisions } satisfies CblDecisionMap
      for (const [issueId, adoption] of replacement?.adoptionByIssue ?? []) {
        entryDecisions[String(adoption.cbl_entry_id)] = selected.has(issueId)
      }
      const idempotencyKey = commitKeyRef.current ?? newIdempotencyKey()
      commitKeyRef.current = idempotencyKey
      const payload: ReplacementCommitPayload = {
        source_list_id: preview.source_list_id,
        content_hash: preview.content_hash,
        revision_sha: preview.revision_sha,
        expected_updated_at: preview.expected_updated_at,
        issue_ids: selectedIssueIds,
        entry_intents: entryIntents,
        overlap_decisions: preview.overlap_decisions ?? null,
        confirm_manual_removals: confirmManualRemovals === true,
        idempotency_key: idempotencyKey,
        series_decisions: decisions.series_decisions,
        entry_decisions: entryDecisions,
      }
      const committed = await customCBLApi.commitReplacement(selectedId, payload)
      return {
        committed,
        sourceLabel: cblSource?.name || cblSource?.source_path || 'the chosen CBL',
      }
    },
    onSuccess: async ({ committed, sourceLabel }) => {
      // The server owns the reversible snapshot. Record the successful write
      // before the follow-up read so a read failure cannot hide the Undo path.
      setUndoSnapshot({
        listId: committed.target_list_id,
        snapshotId: committed.snapshot_id,
        expectedUpdatedAt: committed.updated_at,
      })
      undoKeyRef.current = null
      commitKeyRef.current = null
      setReplaceOpen(false)
      setCblSource(null)
      setCblSubmittedQuery('')
      setCblQuery('')
      setReplaceError(null)
      // Navigate back to the exact owned list, never to a same-named sibling.
      onListSelected?.(committed.target_list_id)
      setMessage(
        `Replaced this Reading List from ${sourceLabel}. Read history and ratings were not changed.`,
      )
      await refreshCommittedList(committed.target_list_id)
    },
    onError: (error) => {
      // A stale/conflicting confirmation changes nothing server-side. Keep the
      // review open so the reader can reopen it against the current version.
      setReplaceError(replacementErrorMessage(error))
    },
  })
  const undoReplacementMutation = useMutation({
    mutationFn: async () => {
      if (!undoSnapshot) throw new Error('No reversible replacement snapshot is available.')
      setListRefreshError(null)
      const idempotencyKey = undoKeyRef.current ?? newIdempotencyKey()
      undoKeyRef.current = idempotencyKey
      const payload: ReplacementUndoPayload = {
        expected_updated_at: undoSnapshot.expectedUpdatedAt,
        snapshot_id: undoSnapshot.snapshotId,
        idempotency_key: idempotencyKey,
      }
      return customCBLApi.undoReplacement(undoSnapshot.listId, payload)
    },
    onSuccess: async (undone) => {
      // Undo has already succeeded; clear its affordance before refreshing so a
      // failed read cannot turn a completed restore into a reported write error.
      setUndoSnapshot(null)
      undoKeyRef.current = null
      setReplaceError(null)
      setMessage(
        'Restored the previous list membership and order. Read history and ratings were not changed.',
      )
      await refreshCommittedList(undone.target_list_id)
    },
    onError: (error) => {
      const detail = decodeCustomCBLError(error)
      if (
        detail.code === 'replacement_undo_stale'
        || detail.code === 'replacement_snapshot_not_found'
      ) {
        setUndoSnapshot(null)
        undoKeyRef.current = null
      }
      setReplaceError(replacementErrorMessage(error))
    },
  })
  const genericUndoMutation = useMutation({
    mutationFn: async () => {
      if (!genericUndo || !selectedId) throw new Error('No saved list state to restore.')
      const current = await customCBLApi.get(selectedId)
      if (current.updated_at !== genericUndo.baseline) {
        throw new Error('This Reading List changed since you saved it. Nothing was restored.')
      }
      return customCBLApi.update(selectedId, {
        ...genericUndo.payload,
        expected_updated_at: current.updated_at,
      })
    },
    onSuccess: async (saved) => {
      await applyUpdatedCustomCBL(queryClient, saved)
      setDraftBaseline(saved)
      setName(saved.name)
      setDescription(saved.description ?? '')
      setEntries(normalizePositions(saved.entries))
      setMode(saved.mode ?? DEFAULT_MODE)
      setGenericUndo(null)
      setMessage('Restored the previous saved list state. Read history and ratings were not changed.')
    },
    onError: () => setGenericUndo(null),
  })
  const isPending = createMutation.isPending || saveMutation.isPending || deleteMutation.isPending || applyMutation.isPending || replaceMutation.isPending || undoReplacementMutation.isPending || genericUndoMutation.isPending
  useEffect(() => {
    onPendingChange?.(isPending)
    return () => onPendingChange?.(false)
  }, [isPending, onPendingChange])
  // The draft and its concurrency token must describe the same revision. A
  // background refetch can update the cache without reseeding the draft.
  const persisted = draftBaseline?.id === selectedId ? draftBaseline : null
  const dirty = useMemo(() => {
    if (!persisted) return false
    return (
      name.trim() !== persisted.name ||
      (description.trim() || '') !== (persisted.description ?? '') ||
      mode !== (persisted.mode ?? DEFAULT_MODE) ||
      !sameEntries(entries, persisted.entries)
    )
  }, [description, entries, mode, name, persisted])
  const entryNames = useMemo(() => {
    const names = new Map<number, string>()
    for (const entry of entries) names.set(entry.issue_id, `${entry.series_name} #${entry.issue_number}`)
    return names
  }, [entries])
  const nameFor = useCallback((issueId: number): string => entryNames.get(issueId) ?? `Issue #${issueId}`, [entryNames])
  const requirements = useMemo(() => computeEntryRequirements(mode, entries), [mode, entries])
  const persistedRequirements = useMemo(
    () => (persisted ? computeEntryRequirements(persisted.mode ?? DEFAULT_MODE, persisted.entries) : new Map<number, number[]>()),
    [persisted],
  )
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
  const issueCards = useIssueCards(visibleEntries.map(({ entry }) => entry.issue_id), { enabled: open })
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
  const progressIndex = getReadingListProgressIndex(entries)
  const progressIssue = entries[progressIndex]
  const nextUnreadIssueId = entries.find((entry) => !entry.skipped && entry.status === 'unread')?.issue_id
  useLayoutEffect(() => {
    // A direct reader URL must not move keyboard focus into the hidden authoring UI.
    if (readerOpen) return
    // Scroll to the progress issue if we have a ref and the IDs match
    if (pendingProgressRevealRef.current !== entries[progressIndex]?.issue_id) return
    if (!currentIssueRef.current) return
    pendingProgressRevealRef.current = null
    requestSemanticScroll(() => {
      const target = currentIssueRef.current
      if (!target) return
      target.scrollIntoView?.({ block: 'center' })
      target.focus({ preventScroll: true })
    })
  }, [entries, currentPage, entrySearch, progressIndex, readerOpen])
  useLayoutEffect(() => {
    if (readerOpen) return
    if (!nextUnreadIssueId) return
    if (pendingUnreadRevealRef.current !== nextUnreadIssueId) return
    if (!currentUnreadIssueRef.current) return
    pendingUnreadRevealRef.current = null
    requestSemanticScroll(() => {
      const target = currentUnreadIssueRef.current
      if (!target) return
      target.scrollIntoView?.({ block: 'center' })
      target.focus({ preventScroll: true })
    })
  }, [entries, currentPage, entrySearch, nextUnreadIssueId, readerOpen])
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
  const returnToProgress = () => {
    if (!progressIssue) return
    pendingProgressRevealRef.current = progressIssue.issue_id
    setEntrySearch('')
    setEntryPage(Math.floor(progressIndex / ENTRY_PAGE_SIZE))
    if (!entrySearch && currentPage === Math.floor(progressIndex / ENTRY_PAGE_SIZE) && currentIssueRef.current) {
      currentIssueRef.current.scrollIntoView?.({ block: 'center' })
      currentIssueRef.current.focus({ preventScroll: true })
      pendingProgressRevealRef.current = null
    }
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
  // of the saved-entry page so no result triggers a per-row fetch.
  const searchResultCards = useIssueCards(searchResults.map((candidate) => candidate.issue_id), { enabled: open })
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
    setEntrySearch('')
    setEntryPage(Math.floor((position - 1) / ENTRY_PAGE_SIZE))
    focusListStart()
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
    setReviewedPreview(null)
    setCblSubmittedQuery('')
    setCblQuery('')
    commitKeyRef.current = null
    undoKeyRef.current = null
    setReplaceError(null)
    setUndoSnapshot(null)
    setListRefreshError(null)
    setGenericUndo(null)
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

  const structuredSaveError = confirmationChanges !== null || cycleError !== null || staleWriteError !== null
  const error =
    exportError ??
    (createCycleError ? null : createMutation.error) ??
    deleteMutation.error ??
    applyMutation.error ??
    (structuredSaveError ? null : saveMutation.error) ??
    detailQuery.error ??
    listsQuery.error
  const errorText = error ? messageFor(error, 'Custom CBL operation failed.') : null
  const warnings = persisted?.warnings ?? []
  const replacement = useMemo(
    () => (reviewedPreview
      ? buildReplacementModel(
        reviewedPreview,
        savedReplacementChoices(draftBaseline?.id === selectedId ? draftBaseline : null),
      )
      : null),
    [reviewedPreview, draftBaseline, selectedId],
  )

  const searchCblSources = (event: FormEvent) => {
    event.preventDefault()
    if (disabled || isPending) return
    setCblSubmittedQuery(cblQuery.trim())
    setCblSource(null)
    setReviewedPreview(null)
    commitKeyRef.current = null
    setReplaceError(null)
  }
  const chooseCblSource = (source: CBLSourceListDiscoveryItem) => {
    if (disabled || isPending) return
    const reload = cblSource?.id === source.id
    setCblSource(source)
    setReviewedPreview(null)
    commitKeyRef.current = null
    setReplaceError(null)
    if (reload) void cblPreviewQuery.refetch()
  }
  const closeReplaceReview = () => {
    if (replaceMutation.isPending) return
    setReplaceOpen(false)
    setCblSource(null)
    setReviewedPreview(null)
    setCblSubmittedQuery('')
    setCblQuery('')
    commitKeyRef.current = null
    setReplaceError(null)
  }
  const undoReplacement = () => {
    if (!undoSnapshot || isPending) return
    undoReplacementMutation.mutate()
  }

  return (
    <section className="rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3" aria-labelledby="custom-cbl-heading">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 id="custom-cbl-heading" ref={customCBLHeadingRef} tabIndex={-1} className="text-sm font-black text-[var(--theme-text-primary)]">Custom CBLs</h3>
          <p className="mt-1 text-xs text-[var(--theme-text-muted)]">Build one ordered list of real comics, choose a strict or loose reading order, and add optional waits.{planId ? ' Apply it to this Reading Plan when ready.' : ''}</p>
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

          {(listsQuery.data?.length ?? 0) > 0 && (
            <label className="block text-xs font-bold uppercase tracking-widest text-[var(--theme-text-muted)]">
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

          {selectedId && persisted && (
            <div className="space-y-4 rounded-xl border border-[var(--theme-border)] p-3">
              <div className="grid gap-3 sm:grid-cols-2">
                <label className="text-xs font-bold uppercase tracking-widest text-[var(--theme-text-muted)]">Name<input value={name} onChange={(event) => setName(event.target.value)} maxLength={200} disabled={disabled || isPending} className="mt-1 min-h-11 w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm normal-case tracking-normal text-[var(--theme-text-primary)] disabled:opacity-50" /></label>
                <label className="text-xs font-bold uppercase tracking-widest text-[var(--theme-text-muted)]">Description<input value={description} onChange={(event) => setDescription(event.target.value)} maxLength={2000} disabled={disabled || isPending} className="mt-1 min-h-11 w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm normal-case tracking-normal text-[var(--theme-text-primary)] disabled:opacity-50" /></label>
              </div>

              <fieldset disabled={disabled || isPending} className="rounded-xl border border-[var(--theme-border)] p-3">
                <legend className="px-1 text-sm font-medium text-[var(--theme-text-primary)]">List mode</legend>
                <div className="grid gap-3 sm:grid-cols-2">
                  <label className="flex items-start gap-2 text-sm text-[var(--theme-text-primary)]">
                    <input type="radio" name={`custom-cbl-mode-${planId}`} value="strict" checked={mode === 'strict'} onChange={() => setMode('strict')} className="mt-1 h-4 w-4" />
                    <span>
                      <span className="font-bold">Strict</span>
                      <span className="block text-xs text-[var(--theme-text-muted)]">Every unread entry waits for all earlier entries, so only this list's first unread issue is available.</span>
                    </span>
                  </label>
                  <label className="flex items-start gap-2 text-sm text-[var(--theme-text-primary)]">
                    <input type="radio" name={`custom-cbl-mode-${planId}`} value="loose" checked={mode === 'loose'} onChange={() => setMode('loose')} className="mt-1 h-4 w-4" />
                    <span>
                      <span className="font-bold">Loose</span>
                      <span className="block text-xs text-[var(--theme-text-muted)]">Entries stand alone unless you add a wait. Placement never blocks progress in another series.</span>
                    </span>
                  </label>
                </div>
                {mode === 'strict' && (
                  <p className="mt-2 text-xs text-[var(--theme-text-muted)]">Strict lists warn when you leave out unread issues from a series you placed here; saving does not silently gate the omitted issues.</p>
                )}
              </fieldset>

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
                    <h4 className="text-sm font-bold text-[var(--theme-text-primary)]">Ordered issues ({entries.length})</h4>
                    {nextUnreadIssueId && (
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
                  <label className="block text-sm text-[var(--theme-text-primary)]">
                    Find an issue already in this list
                    <input
                      type="search"
                      aria-label="Find an issue in this reading list"
                      value={entrySearch}
                      onChange={(event) => { setEntrySearch(event.target.value); setEntryPage(0) }}
                      placeholder="Search titles or issue numbers"
                      className="mt-1 min-h-11 w-full rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm text-[var(--theme-text-primary)]"
                    />
                  </label>
                  <div className="flex flex-wrap items-end gap-2">
                    <label className="text-sm text-[var(--theme-text-primary)]">
                      Jump to position
                      <input
                        aria-label="Jump to reading list position"
                        type="number"
                        inputMode="numeric"
                        min={1}
                        max={entries.length}
                        value={jumpPosition}
                        onChange={(event) => setJumpPosition(event.target.value)}
                        className="mt-1 block min-h-11 w-28 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm"
                      />
                    </label>
                    <button type="button" disabled={!Number.isSafeInteger(Number(jumpPosition)) || Number(jumpPosition) < 1 || Number(jumpPosition) > entries.length} onClick={jumpToPosition} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-4 text-sm font-semibold text-[var(--theme-text-primary)] disabled:opacity-40">Go to position</button>
                  </div>
                  <p aria-live="polite" className="text-xs text-[var(--theme-text-muted)]">
                    {matchedEntries.length} matching issues · Page {currentPage + 1} of {pageCount}
                  </p>
                  <div className="flex items-center justify-between gap-2">
                    <button type="button" onClick={() => goToPage(currentPage - 1)} disabled={currentPage === 0} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-semibold disabled:opacity-40">Previous 30</button>
                    <button type="button" onClick={() => goToPage(currentPage + 1)} disabled={currentPage >= pageCount - 1} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-semibold disabled:opacity-40">Next 30</button>
                  </div>
                </div>
              )}

              <ReadingListSeriesSkipControls
                entries={entries}
                disabled={disabled || isPending}
                onSeriesSkipChange={setSeriesSkipped}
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
                      const isProgress = entry.issue_id === progressIssue?.issue_id
                      const isNextUnread = entry.issue_id === nextUnreadIssueId
                      if (isProgress || currentIssueRef.current === el) currentIssueRef.current = isProgress ? el : null
                      if (isNextUnread || currentUnreadIssueRef.current === el) currentUnreadIssueRef.current = isNextUnread ? el : null
                    }}
                    mode={mode}
                    waitingOn={requirements.get(entry.issue_id) ?? []}
                    nameOf={nameFor}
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
                  />
                ))}
              </ol>
              {matchedEntries.length === 0 && entries.length > 0 && (
                <p className="text-sm text-[var(--theme-text-muted)]">No issues match this search. Clear the search to see the complete list.</p>
              )}
              {entries.length > ENTRY_PAGE_SIZE && (
                <div className="flex items-center justify-between gap-3">
                  <button type="button" onClick={() => goToPage(currentPage - 1)} disabled={currentPage === 0} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm disabled:opacity-40">Previous 30</button>
                  <button type="button" onClick={() => goToPage(currentPage + 1)} disabled={currentPage >= pageCount - 1} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm disabled:opacity-40">Next 30</button>
                </div>
              )}
              {entries.length === 0 && <p className="text-sm text-[var(--theme-text-muted)]">This custom CBL is empty. Search for issues above to build it.</p>}
              <p className="text-xs text-[var(--theme-text-muted)]">Skipping an issue here ignores it only in this list. It stays in your collection and other lists. Use your collection exclusions to remove a comic everywhere.</p>

              <button
                type="button"
                onClick={() => {
                  const nextOpen = !readerOpen
                  if (initialListId === undefined) {
                    setLegacyReaderOpen(nextOpen)
                    return
                  }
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
                  backTo={planId ? `/continuity-plans/${planId}` : `/reading-lists/${selectedId}`}
                  recoveryEnabled={planId === undefined}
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

                    {cblSource && cblPreviewQuery.isPending && (
                      <p role="status" className="text-sm text-[var(--theme-text-muted)]">
                        Reconciling the chosen CBL against this list…
                      </p>
                    )}

                    {cblSource && cblPreviewQuery.isError && (
                      <div className="space-y-2 rounded-xl border border-[var(--theme-border)] p-3">
                        <p role="alert" className="text-sm text-[var(--theme-danger)]">
                          {messageFor(cblPreviewQuery.error, 'Unable to preview the chosen CBL source.')}
                        </p>
                        <button
                          type="button"
                          onClick={() => void cblPreviewQuery.refetch()}
                          disabled={disabled || isPending}
                          className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                        >
                          Retry preview
                        </button>
                      </div>
                    )}

                    {replacement && cblSource && (
                      <>
                        {replacement.unresolvedCount > 0 && (
                          <p className="text-xs text-[var(--theme-warning)]">
                            {replacement.unresolvedCount} source {replacement.unresolvedCount === 1 ? 'entry is' : 'entries are'} not in your library yet and cannot join a Reading List until resolved. They are left out of this review.
                          </p>
                        )}
                        <CblReplaceReviewPanel
                          key={replacementReviewVersion(reviewedPreview)}
                          listName={replacement.targetListName}
                          listId={replacement.targetListId}
                          mode={mode}
                          before={replacement.before}
                          after={replacement.after}
                          pending={isPending}
                          onConfirm={(selectedIssueIds, confirmManualRemovals) =>
                            replaceMutation.mutate({
                              issueIds: selectedIssueIds,
                              confirmManualRemovals,
                            })
                          }
                          onCancel={closeReplaceReview}
                          onUndo={undoSnapshot ? undoReplacement : undefined}
                        />
                      </>
                    )}

                    {replaceError && (
                      <p role="alert" className="text-sm text-[var(--theme-danger)]">{replaceError}</p>
                    )}
                  </div>
                )}

                {listRefreshError && (
                  <div className="flex flex-wrap items-center gap-2">
                    <p role="alert" className="text-xs text-[var(--theme-error)]">
                      {listRefreshError.message}
                    </p>
                    <button
                      type="button"
                      data-testid="reload-list"
                      onClick={() => void refreshCommittedList(listRefreshError.listId)}
                      disabled={disabled || isPending}
                      className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                    >
                      Reload list
                    </button>
                  </div>
                )}
                {undoSnapshot && !replaceOpen && (
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      onClick={undoReplacement}
                      data-testid="undo-replacement"
                      disabled={disabled || isPending || dirty}
                      className="min-h-10 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                    >
                      {undoReplacementMutation.isPending ? 'Undoing…' : 'Undo last replacement'}
                    </button>
                    <span className="text-xs text-[var(--theme-text-muted)]">
                      Restores the previous saved list state; read history and ratings stay.
                    </span>
                  </div>
                )}
                {genericUndo && !replaceOpen && (
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      onClick={() => genericUndoMutation.mutate()}
                      disabled={disabled || isPending || dirty}
                      className="min-h-10 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                    >
                      {genericUndoMutation.isPending ? 'Undoing…' : 'Undo last save'}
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
                <button type="button" onClick={() => saveMutation.mutate({ confirmed: null, undo: persisted ? buildWritePayload(persisted.name, persisted.description ?? '', persisted.mode ?? DEFAULT_MODE, persisted.entries, null, checkpointTargetsFor(persisted.entries)) : null })} disabled={!dirty || !name.trim() || disabled || isPending} className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] disabled:opacity-50">{saveMutation.isPending ? 'Saving…' : 'Save custom CBL'}</button>
                <button type="button" onClick={() => { saveMutation.reset(); setMessage(null); setLoadedListId(null); }} disabled={!dirty || disabled || isPending} className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50">Cancel</button>
                {planId && (<button type="button" onClick={() => applyMutation.mutate()} disabled={dirty || entries.length === 0 || disabled || isPending} className="min-h-11 rounded-xl border border-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-continuity-accent)] disabled:opacity-50">{applyMutation.isPending ? 'Applying…' : 'Apply to this Reading Plan'}</button>)}
                <button type="button" onClick={() => void exportList()} disabled={dirty || entries.length === 0 || disabled || isPending} className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50">Export .cbl</button>
                <button type="button" onClick={() => { deleteMutation.reset(); deleteReturnFocusRef.current = null; setConfirmDeleteOpen(true) }} disabled={disabled || isPending} className="min-h-11 rounded-xl border border-[var(--theme-danger)] px-4 text-sm font-bold text-[var(--theme-danger)] disabled:opacity-50">Delete</button>
              </div>
              {dirty && <p className="text-xs text-[var(--theme-warning)]">Save this custom CBL before applying or exporting it.</p>}
            </div>
          )}

          {warnings.length > 0 && (
            <div className="rounded-xl border border-[var(--theme-warning)]/60 p-3" aria-live="polite">
              <p className="text-xs font-bold uppercase tracking-wider text-[var(--theme-warning)]">Coverage warnings</p>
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
          {cycleError && <p role="alert" className="text-sm text-[var(--theme-warning)]">{cycleError}</p>}
          {staleWriteError && (
            <div role="alert" className="space-y-2 rounded-xl border border-[var(--theme-warning)]/60 p-3">
              <p className="text-sm text-[var(--theme-warning)]">{staleWriteError}</p>
              <button type="button" onClick={() => { void detailQuery.refetch().then((result) => { if (result.isSuccess) { saveMutation.reset(); setLoadedListId(null) } }) }} className="min-h-10 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)]">Refresh latest list</button>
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
        <p className="text-sm text-[var(--theme-text-muted)]">
          Permanently delete <span className="font-bold text-[var(--theme-text-primary)]">{persisted?.name}</span>?
        </p>
        <p className="text-sm text-[var(--theme-text-muted)]">This removes the Reading List together with its entries and reading order. Read history and ratings for those comics are not changed.</p>
      </ConfirmDialog>
      <Modal
        isOpen={confirmationChanges !== null}
        title="Confirm waiting changes"
        onClose={() => saveMutation.reset()}
      >
        <div className="space-y-4">
          <p className="text-sm text-[var(--theme-text-muted)]">This edit changes which issues wait on which. Review the new waits, then confirm to save. Cancel keeps the saved list exactly as it is.</p>
          <ul className="space-y-2" aria-label="Waiting changes">
            {(confirmationChanges ?? []).map((change) => (
              <li key={change.issue_id} className="rounded-xl border border-[var(--theme-border)] p-3 text-sm text-[var(--theme-text-primary)]">{describePredecessorChange(change)}</li>
            ))}
          </ul>
          <div className="flex flex-wrap justify-end gap-2">
            <button type="button" onClick={() => saveMutation.reset()} disabled={saveMutation.isPending} className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50">Cancel</button>
            <button type="button" onClick={() => saveMutation.mutate({ confirmed: saveErrorDetail?.predecessorChanges ?? null, undo: persisted ? buildWritePayload(persisted.name, persisted.description ?? '', persisted.mode ?? DEFAULT_MODE, persisted.entries, null, checkpointTargetsFor(persisted.entries)) : null })} disabled={saveMutation.isPending} className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] disabled:opacity-50">{saveMutation.isPending ? 'Saving…' : 'Confirm and save'}</button>
          </div>
        </div>
      </Modal>
    </section>
  )
}
