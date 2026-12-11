import axios from 'axios'
import { FormEvent, Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { CblAdoptionConfirmModal } from '../components/CblAdoptionConfirmModal'
import { CblAdoptionSummary } from '../components/CblAdoptionSummary'
import { CblSourceHeading } from '../components/CblSourceHeading'
import { CblBrowsePagination } from '../components/CblBrowsePagination'
import ReadingGraphOverlapDialog from '../components/ReadingGraphOverlapDialog'
import ReadingGraphSummary from '../components/ReadingGraphSummary'
import TriStateCheckbox from '../components/TriStateCheckbox'
import { isAmbiguousNetworkFailure } from '../hooks/rollMutationReconciliation'
import { applyCommittedCblAdoption } from '../query/cacheEffects'
import { queryKeys } from '../query/queryKeys'
import { customCBLApi } from '../services/api-custom-cbl'
import { CblSourceDetailPanel } from '../components/CblSourceDetailPanel'
import CompactIssueCardTrigger from '../components/CompactIssueCardTrigger'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'
import {
  cblSourcesApi,
  type CBLAdoptionCommitResult,
  type CBLAdoptionPlanChoices,
  type CBLAdoptionPreview,
  type CBLAdoptionPreviewEntry,
  type CBLSourceListDiscoveryItem,
} from '../services/api-cbl-sources'
import {
  globalCblDefinitionsApi,
  type GlobalCblDefinitionSummary,
} from '../services/api-global-cbl-definitions'
import {
  canonicalListId,
  forgetOwnedCblList,
  parseCommittedOverlapDecisions,
  parseCommittedSelections,
  readOwnedCblList,
  restoreCommittedChoices,
  restoreOverlapChoices,
  saveOwnedCblList,
  type OwnedCblListLink,
} from '../utils/cblAdoptionOwnership'
import {
  buildReadingGraphRequest,
  hasGenuineOverlap,
  overlapChoicePayload,
  readingGraphSeriesLabel,
  unresolvedOverlaps,
  withLocalChoices,
  type ReadingGraphChoices,
} from '../utils/readingGraphOverlaps'
import {
  readingGraphApi,
  type ReadingGraphOverlapChoiceId,
  type ReadingGraphPreview,
} from '../services/api-reading-graph'
import {
  applyCblAdoptionChoices,
  buildCblSeriesGroups,
  cblEntryCheckboxLabel,
  type CblSeriesGroup,
} from '../utils/cblAdoptionPlan'
import { identityResolutionReason } from '../utils/cblResolutionReason'
import { displayCblRepository, displayCblSourceTitle } from '../utils/cblSourceDisplay'
import { catalogTotalLabel, isStaleBrowsePosition } from '../utils/cblCatalogBrowse'
import { isObject, isString } from '../utils/runtimeChecks'
import { countPhraseWithArticle } from '../utils/countPhraseWithArticle'
import { cblBrowseResultState } from '../utils/cblBrowseResultState'

/** Shown when a source list declares neither a readable title nor a usable path. */
const FALLBACK_SOURCE_TITLE = 'CBL source'

/**
 * One catalog page. The API caps pages at 100; 50 keeps a folder's folders and
 * sources above the fold on a phone without hiding the total result count.
 */
const PAGE_SIZE = 50

interface CatalogErrorState {
  message: string
  recover: 'browse-root' | 'retry'
}

/** Translate a browse failure into reader-facing copy and a recovery action. */
function catalogErrorState(error: Error): CatalogErrorState {
  if (axios.isAxiosError(error)) {
    const status = error.response?.status
    if (status === 404) {
      return {
        message: 'This folder is no longer in the shared CBL catalog.',
        recover: 'browse-root',
      }
    }
    if (status === 400) {
      return {
        message: 'That CBL folder path is not valid. Browse the catalog from the top.',
        recover: 'browse-root',
      }
    }
    if (status === 503) {
      return {
        message: 'The shared CBL catalog is temporarily unavailable. Try again in a moment.',
        recover: 'retry',
      }
    }
  }
  return {
    message: errorMessage(error, 'Unable to load the shared CBL catalog.'),
    recover: 'retry',
  }
}

/** Count sources without inventing a plural. */
function sourceCountLabel(count: number): string {
  return `${count} ${count === 1 ? 'source' : 'sources'}`
}

/** Build the in-app URL for one browse position, excluding any open preview. */
function browseHref(folder: string, query: string, page: number): string {
  const params = new URLSearchParams()
  if (folder) params.set('folder', folder)
  if (query) params.set('q', query)
  if (page > 1) params.set('page', String(page))
  const search = params.toString()
  return search ? `/cbl-sources?${search}` : '/cbl-sources'
}

function statusLabel(entry: CBLAdoptionPreviewEntry): string {
  switch (entry.adoption_decision) {
    case 'included_existing':
      if (entry.resolution_status === 'resolved_via_title_number_fallback') {
        return 'Already in ComicPile · matched by title'
      }
      return entry.read_status === 'read' ? 'Already in ComicPile · read' : 'Already in ComicPile'
    case 'would_create_missing':
      return 'Missing · will be added'
    case 'awaiting_opt_in':
      return 'Missing · choose whether to add'
    case 'excluded':
      return entry.adoption_class === 'ambiguous_unresolved' ? 'Skipped' : 'Excluded'
    case 'unresolved':
      return 'Needs resolution before commit'
  }
}

function statusClass(entry: CBLAdoptionPreviewEntry): string {
  if (entry.adoption_decision === 'included_existing') return 'text-[var(--theme-success)]'
  if (entry.adoption_decision === 'would_create_missing') return 'text-[var(--theme-text-primary)]'
  if (entry.adoption_decision === 'unresolved') return 'text-[var(--theme-warning)]'
  return 'text-[var(--theme-text-muted)]'
}

function errorMessage(error: Error, fallback: string): string {
  if (axios.isAxiosError(error)) {
    const detail = error.response?.data?.detail
    if (isString(detail) && detail.trim()) return detail
    if (detail && isObject(detail) && 'message' in detail && isString(detail.message)) {
      return detail.message
    }
  }
  return error instanceof Error && error.message ? error.message : fallback
}

/**
 * Describe how many of a volume's issues are currently included.
 *
 * @param group - The Comic Vine volume group shown in the checklist.
 * @returns A short reader-facing count.
 */
function groupSelectionLabel(group: CblSeriesGroup): string {
  if (group.selectableEntries.length === 0) return 'Needs resolution'
  return `${group.selectedCount} of ${group.selectableEntries.length} selected`
}

/**
 * Standalone CBL browser: find a trusted reading-order source, preview its
 * consequences without mutation, then commit it into the reader's own
 * source-linked Reading List with one explicit decision. The first add creates
 * the list; a repeat add or a revised selection updates that same list ID.
 * Selecting the source is the data entry — the reader never re-types titles,
 * issue numbers, or source order, and no legacy Reading Plan is involved.
 */
type DefinitionAction =
  | { kind: 'adopt'; definitionId: number }
  | { kind: 'remove'; definitionId: number; adoptionId: number }

export default function CblBrowserPage() {
  const navigate = useNavigate()
  const location = useLocation()
  const queryClient = useQueryClient()
  const [searchParams, setSearchParams] = useSearchParams()
  const [definitionAction, setDefinitionAction] = useState<DefinitionAction | null>(null)
  const [definitionMessage, setDefinitionMessage] = useState<string | null>(null)

  const globalDefsQuery = useQuery({
    queryKey: queryKeys.globalCblDefinitions.list(20, null),
    queryFn: () => globalCblDefinitionsApi.list({ pageSize: 20 }),
    staleTime: 30_000,
  })

  const adoptDefinition = useMutation({
    mutationFn: (definitionId: number) => globalCblDefinitionsApi.adopt(definitionId),
    onMutate: (definitionId) => {
      setDefinitionAction({ kind: 'adopt', definitionId })
      setDefinitionMessage(null)
    },
    onSuccess: async (result) => {
      setDefinitionMessage(
        result.already_adopted
          ? 'You already adopted this shared definition. Your personal Reading List is unchanged.'
          : 'Shared definition adopted. Your personal Reading List was created from the shared definition.',
      )
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all() }),
        queryClient.invalidateQueries({ queryKey: queryKeys.customCBLs.list() }),
        queryClient.invalidateQueries({ queryKey: queryKeys.customCBLs.detail(result.custom_cbl_list_id) }),
        queryClient.invalidateQueries({ queryKey: queryKeys.customCBLs.reader(result.custom_cbl_list_id) }),
      ])
    },
    onError: (error) => {
      setDefinitionMessage(error instanceof Error ? error.message : 'Unable to adopt this shared definition.')
    },
    onSettled: () => setDefinitionAction(null),
  })

  const removeDefinitionAdoption = useMutation({
    mutationFn: ({ definitionId, adoptionId }: { definitionId: number; adoptionId: number }) =>
      globalCblDefinitionsApi.removeAdoption(definitionId, adoptionId),
    onMutate: ({ definitionId, adoptionId }) => {
      setDefinitionAction({ kind: 'remove', definitionId, adoptionId })
      setDefinitionMessage(null)
    },
    onSuccess: async (_void, variables) => {
      setDefinitionMessage('Adoption removed for you. The shared definition and other readers were not changed.')
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all() }),
        queryClient.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
      ])
      // also refresh any personal list that may have been removed
      void variables
    },
    onError: (error) => {
      setDefinitionMessage(error instanceof Error ? error.message : 'Unable to remove this adoption.')
    },
    onSettled: () => setDefinitionAction(null),
  })

  // The browse position lives in the URL so preview opens in place and Back
  // restores the same folder, search, and page.
  const folder = searchParams.get('folder')?.trim() ?? ''
  const submittedQuery = searchParams.get('q')?.trim() ?? ''
  const requestedPage = Number.parseInt(searchParams.get('page') ?? '', 10)
  const page = Number.isInteger(requestedPage) && requestedPage > 0 ? requestedPage : 1
  // A `list` query parameter opens one shared source list in place, so a
  // comparison result can link straight to the source detail it names.
  const requestedListId = searchParams.get('list')
  const parsedListId = requestedListId ? Number.parseInt(requestedListId, 10) : Number.NaN
  const deepLinkedListId = Number.isInteger(parsedListId) && parsedListId > 0 ? parsedListId : null

  const [queryDraft, setQueryDraft] = useState(submittedQuery)
  const [customizing, setCustomizing] = useState(false)
  const [confirmOpen, setConfirmOpen] = useState(false)
  const [seriesDecisions, setSeriesDecisions] = useState<Record<string, boolean>>({})
  const [entryDecisions, setEntryDecisions] = useState<Record<string, boolean>>({})
  const [expandedGroups, setExpandedGroups] = useState<Record<string, boolean>>({})
  /**
   * Reader choices keyed by source list id, so returning to a previously
   * reviewed source restores its selections and unresolved warnings instead
   * of silently resetting them (#4014).
   */
  const [sourceDecisions, setSourceDecisions] = useState<
    Record<number, {
      content_hash: string
      series: Record<string, boolean>
      entries: Record<string, boolean>
    }>
  >({})
  // Ref to access current sourceDecisions in useEffect without adding it to deps.
  // sourceDecisions is deliberately omitted from the stale-detection effect's
  // dependency array: that effect clears sourceDecisions on a content-hash
  // mismatch, so including it would re-trigger the effect after every clear and
  // restart a render loop. The ref reads the latest saved decisions without
  // scheduling a re-render (CblBrowserPage.tsx:236-249).
  const sourceDecisionsRef = useRef(sourceDecisions)
  sourceDecisionsRef.current = sourceDecisions
  const [staleReview, setStaleReview] = useState(false)
  const [ambiguousCommit, setAmbiguousCommit] = useState(false)
  /** The commit response omitted a canonical list ID; never fall back to a plan. */
  const [commitMissingListId, setCommitMissingListId] = useState(false)
  /**
   * Committed source-linked Reading List pointer for the source on screen.
   * Loaded from committed state on source change and refreshed after a commit;
   * it is never inferred from a display name or a legacy plan.
   */
  const [ownedLink, setOwnedLink] = useState<OwnedCblListLink | null>(null)
  /** One idempotency key per pending source so an ambiguous retry cannot double-commit. */
  const idempotencyKeys = useRef<Record<number, string>>({})
  /** Prevent the committed-choice restore effect from rewriting later local edits. */
  const restoredLinkRef = useRef<string | null>(null)
  /**
   * Series-level answers for the prospective graph. Keyed by the server's
   * stable overlap identity; restored from saved decisions on reopen.
   */
  const [overlapChoices, setOverlapChoices] = useState<ReadingGraphChoices>({})
  const [graphDialogOpen, setGraphDialogOpen] = useState(false)
  /** Whether finishing the questionnaire should continue into the add confirmation. */
  const [graphDialogContinuesAdd, setGraphDialogContinuesAdd] = useState(false)
  /**
   * Source id of the current or most recent commit attempt. Commit callbacks
   * compare it with the viewed source so a settled Add never rewrites another
   * source's view, and a stale settled result gets discarded.
   */
  const [commitSourceId, setCommitSourceId] = useState<number | null>(null)
  /** The deep-linked source currently on screen, read by late-settling commit callbacks. */
  const viewedSourceIdRef = useRef<number | null>(null)
  const graphPreviewRef = useRef<ReadingGraphPreview | null>(null)
  const commitMutationRef = useRef<{ isPending: boolean; reset: () => void } | null>(null)

  // Keep the visible search field aligned with the URL, including browser Back.
  useEffect(() => {
    setQueryDraft(submittedQuery)
  }, [submittedQuery])

  // Late-settling commit callbacks read this mirror instead of a stale closure
  // so they can tell whether the reader still looks at the source they added.
  // Assign during render rather than in an effect: a request can settle between
  // a Back/Forward render and its effects, and the callbacks must already see
  // the new view then.
  viewedSourceIdRef.current = deepLinkedListId

  useEffect(() => {
    setCustomizing(false)
    setConfirmOpen(false)
    setSeriesDecisions({})
    setEntryDecisions({})
    setExpandedGroups({})
    setStaleReview(false)
    setAmbiguousCommit(false)
    setCommitMissingListId(false)
    setOverlapChoices({})
    setGraphDialogOpen(false)
    setGraphDialogContinuesAdd(false)
    setOwnedLink(deepLinkedListId === null ? null : readOwnedCblList(deepLinkedListId))
    restoredLinkRef.current = null
    // Restore the checklist saved for the source the URL now shows (#4014),
    // after the reset above, so Back/Forward and the results list both return
    // the reader to the choices they already made.
    if (deepLinkedListId !== null) {
      const saved = sourceDecisionsRef.current[deepLinkedListId]
      if (saved) {
        setSeriesDecisions(saved.series)
        setEntryDecisions(saved.entries)
      }
    }
    // A commit still running belongs to the reader, not to whichever source
    // Back/Forward just re-opened: keep it tracked so the pending Add stays
    // blocked, and only discard a settled result (its callbacks check the
    // view before they navigate or surface errors).
    const mutation = commitMutationRef.current
    if (mutation && !mutation.isPending) mutation.reset()
  }, [deepLinkedListId])

  /**
   * Browse the shared catalog immediately: entering the page shows the root
   * folders and sources without requiring a search submission.
   */
  const browseQuery = useQuery({
    queryKey: queryKeys.cblSources.browse(folder, submittedQuery, page),
    queryFn: () =>
      cblSourcesApi.browse({ folder, query: submittedQuery, page, pageSize: PAGE_SIZE }),
    placeholderData: keepPreviousData,
    staleTime: 5 * 60 * 1000, // 5 minutes
    gcTime: 15 * 60 * 1000, // 15 minutes
  })
  const browsePage = browseQuery.data ?? null
  const browseStale = isStaleBrowsePosition(browsePage, browseQuery.isFetching, folder, submittedQuery, page)

  // The server clamps an out-of-range page to the last valid page (#5381).
  // Adopt the returned page in the URL so Previous/Next step from the page
  // actually shown instead of the stale requested one.
  const servedPage = browsePage && !browseQuery.isPlaceholderData ? browsePage.page : null
  useEffect(() => {
    if (servedPage === null || servedPage === page) return
    setSearchParams(
      (current) => {
        const params = new URLSearchParams(current)
        if (servedPage > 1) params.set('page', String(servedPage))
        else params.delete('page')
        return params
      },
      { replace: true },
    )
  }, [servedPage, page, setSearchParams])
  const selectedSource =
    deepLinkedListId !== null
      ? (browsePage?.items.find((item) => item.id === deepLinkedListId) ?? null)
      : null
  const selectedSourceTitle = selectedSource
    ? (displayCblSourceTitle(selectedSource.name, selectedSource.source_path) ??
      FALLBACK_SOURCE_TITLE)
    : null

  const previewQuery = useQuery({
    queryKey: selectedSource
      ? queryKeys.cblSources.preview(selectedSource.id)
      : queryKeys.cblSources.preview(0),
    queryFn: () => {
      if (!selectedSource) throw new Error('Choose a CBL source first.')
      return cblSourcesApi.preview(selectedSource.id)
    },
    enabled: selectedSource !== null,
    staleTime: 10 * 60 * 1000, // 10 minutes
    gcTime: 20 * 60 * 1000, // 20 minutes
  })

  /** Re-read the committed choices of the source-linked list on reopen. */
  const ownedListQuery = useQuery({
    queryKey: ownedLink
      ? queryKeys.customCBLs.detail(ownedLink.listId)
      : queryKeys.customCBLs.detail(0),
    queryFn: () => {
      if (!ownedLink) throw new Error('No linked Reading List.')
      return customCBLApi.get(ownedLink.listId)
    },
    enabled: ownedLink !== null,
    staleTime: 0,
    retry: false,
  })

  interface CommitVariables {
    source: CBLSourceListDiscoveryItem
    preview: CBLAdoptionPreview
    idempotencyKey: string
    listVersion: number | null
  }

  const commitSourceOnce = (variables: CommitVariables) => {
    const choices: CBLAdoptionPlanChoices = {
      series_decisions: seriesDecisions,
      entry_decisions: entryDecisions,
      overlap_decisions: overlapChoicePayload(graphQuery.data ?? null, overlapChoices),
      list_version: variables.listVersion,
      idempotency_key: variables.idempotencyKey,
    }
    return cblSourcesApi.commitSource(variables.source.id, variables.preview, choices)
  }

  const finishCommit = async (committed: CBLAdoptionCommitResult, variables: CommitVariables) => {
    const listId = canonicalListId(committed)
    if (listId === null) {
      // A response without the canonical list identity is not a successful
      // adoption. Never navigate to the legacy compatibility plan.
      if (viewedSourceIdRef.current === variables.source.id) setCommitMissingListId(true)
      return
    }
    const link: OwnedCblListLink = {
      sourceId: variables.source.id,
      listId,
      listVersion: committed.list_version ?? variables.listVersion ?? 0,
      contentHash: variables.preview.source.content_hash,
      revisionSha: variables.preview.source.revision_sha,
    }
    saveOwnedCblList(link)
    setOwnedLink(link)
    restoredLinkRef.current = `${link.sourceId}:${link.listId}`
    delete idempotencyKeys.current[variables.source.id]
    // The write is real no matter which source the view shows, so the caches
    // must learn the canonical list. Navigation still belongs to the view the
    // reader was on: Back during the awaits must not hijack it.
    await applyCommittedCblAdoption(queryClient, listId)
    if (viewedSourceIdRef.current === variables.source.id) {
      setAmbiguousCommit(false)
      setCommitMissingListId(false)
      navigate(`/reading-lists/${listId}`)
    }
  }

  const commitMutation = useMutation({
    mutationFn: commitSourceOnce,
    onSuccess: finishCommit,
    onError: async (commitError, variables) => {
      // Only surface messages or navigate for the view that made the request:
      // Back while a commit is in flight must not hijack the new view.
      if (axios.isAxiosError(commitError) && commitError.response?.status === 409) {
        delete idempotencyKeys.current[variables.source.id]
        if (viewedSourceIdRef.current === variables.source.id) setStaleReview(true)
        return
      }
      if (!isAmbiguousNetworkFailure(commitError)) return
      // A lost response can still mean the write settled. Retry with the exact
      // same key and payload so the server replays its receipt instead of
      // writing twice. No legacy plan lookup or second save path is involved.
      try {
        const retried = await commitSourceOnce(variables)
        await finishCommit(retried, variables)
        return
      } catch {
        // Recovery still cannot confirm whether the write settled.
      }
      if (viewedSourceIdRef.current === variables.source.id) setAmbiguousCommit(true)
    },
  })

  // The source-change effect reads the latest mutation without reacting to its state.
  commitMutationRef.current = commitMutation

  // Discard a settled commit that belongs to a different source than the one
  // on screen: its callbacks no longer own this view, and a stale result must
  // not linger into the next Add.
  const { isPending: commitIsPending, reset: resetCommitMutation } = commitMutation
  useEffect(() => {
    if (!commitIsPending && commitSourceId !== null && commitSourceId !== deepLinkedListId) {
      resetCommitMutation()
      setCommitSourceId(null)
    }
  }, [commitSourceId, deepLinkedListId, commitIsPending, resetCommitMutation])

  // Persist the reader's choices per source so returning to a reviewed source
  // restores them instead of resetting the checklist (#4014). The source's
  // content_hash is saved alongside the choices so a changed source cannot
  // silently apply stale entry overrides to new cbl_entry_id rows.
  useEffect(() => {
    if (!selectedSource) return
    if (!previewQuery.data) return
    const previewData = previewQuery.data
    setSourceDecisions((current) => ({
      ...current,
      [selectedSource.id]: {
        content_hash: previewData.source.content_hash,
        series: seriesDecisions,
        entries: entryDecisions,
      },
    }))
  }, [selectedSource, seriesDecisions, entryDecisions, previewQuery.data])

  // If the source's content changed since choices were saved, the saved
  // entryDecisions no longer match the new cbl_entry_id rows. Discard the
  // stale overrides and require a fresh review before committing.
  useEffect(() => {
    if (!selectedSource || !previewQuery.data) return
    const saved = sourceDecisionsRef.current[selectedSource.id]
    if (!saved) return
    if (!saved.content_hash || saved.content_hash === previewQuery.data.source.content_hash) return
    setSourceDecisions((current) => {
      const next = { ...current }
      delete next[selectedSource.id]
      return next
    })
    setSeriesDecisions({})
    setEntryDecisions({})
    setStaleReview(true)
    setConfirmOpen(false)
  }, [selectedSource, previewQuery.data])

  const hasChoices =
    Object.keys(seriesDecisions).length > 0 || Object.keys(entryDecisions).length > 0
  const preview = useMemo(() => {
    if (!previewQuery.data) return null
    // Project the reader's local include/exclude/skip decisions onto the server
    // preview as soon as they exist, so the "need attention" count and Add state
    // react immediately. With no local choices the server summary is already
    // authoritative and must not be re-derived here.
    return hasChoices
      ? applyCblAdoptionChoices(previewQuery.data, seriesDecisions, entryDecisions)
      : previewQuery.data
  }, [previewQuery.data, seriesDecisions, entryDecisions, hasChoices])
  /**
   * Reopen: the owned list is the authority for committed choices. Restore them
   * once, only when its stored source fingerprint still matches the preview;
   * a changed source must never silently receive another revision's overrides.
   */
  useEffect(() => {
    if (!ownedLink || !previewQuery.data || !ownedListQuery.data) return
    const key = `${ownedLink.sourceId}:${ownedLink.listId}`
    if (restoredLinkRef.current === key) return
    restoredLinkRef.current = key
    const detail = ownedListQuery.data
    if (
      detail.source_content_hash !== ownedLink.contentHash
      || detail.source_revision_sha !== ownedLink.revisionSha
    ) {
      forgetOwnedCblList(ownedLink.sourceId)
      setOwnedLink(null)
      setStaleReview(true)
      setConfirmOpen(false)
      return
    }
    const restored = restoreCommittedChoices(
      previewQuery.data,
      parseCommittedSelections(detail.selections),
    )
    setSeriesDecisions(restored.series)
    setEntryDecisions(restored.entries)
    setOverlapChoices(restoreOverlapChoices(parseCommittedOverlapDecisions(detail.overlap_decisions)))
    setAmbiguousCommit(false)
  }, [ownedLink, previewQuery.data, ownedListQuery.data])

  const isPreviewing = previewQuery.isFetching
  const isCommitting = commitMutation.isPending
  const seriesGroups = useMemo(() => (preview ? buildCblSeriesGroups(preview) : []), [preview])

  // Expanded rows naming an exact owned issue share one bounded card batch;
  // source-only or missing entries carry no owned card at all.
  const visibleOwnedIssueIds = useMemo(
    () => {
      const ids: number[] = []
      for (const group of seriesGroups) {
        if (!expandedGroups[group.id]) continue
        for (const entry of group.entries) {
          if (entry.adoption_class === 'existing' && entry.resolved_issue_id != null) {
            ids.push(entry.resolved_issue_id)
          }
        }
      }
      return ids
    },
    [seriesGroups, expandedGroups],
  )
  const ownedCardsQuery = useIssueCards(visibleOwnedIssueIds)
  const ownedCardsByIssue = useMemo(() => indexIssueCards(ownedCardsQuery.data), [ownedCardsQuery.data])

  /**
   * The graph preview follows the reader's checklist and answers. `preview` is
   * already a local projection of the checklist, so unchecking a whole volume
   * removes its conflicts from the next graph request. Only resolved positions
   * are sent: missing comics do not exist in the graph yet, and the preview API
   * rejects unresolved source positions (#4014).
   */
  const includedPositions = useMemo(
    () =>
      preview
        ? preview.entries
            .filter((entry) => entry.adopted && entry.resolved_issue_id !== null)
            .map((entry) => entry.cbl_position)
        : [],
    [preview],
  )
  const graphQuery = useQuery({
    queryKey: queryKeys.readingGraph.preview(
      selectedSource?.id ?? 0,
      includedPositions,
      overlapChoices,
    ),
    queryFn: () => {
      if (!selectedSource) throw new Error('Choose a CBL source first.')
      return readingGraphApi.preview(
        selectedSource.id,
        buildReadingGraphRequest(includedPositions, graphPreviewRef.current, overlapChoices),
      )
    },
    enabled: selectedSource !== null && preview !== null,
    placeholderData: (previous) => previous,
    retry: false,
  })
  const graphServerPreview = graphQuery.data ?? null
  // Keep the latest server preview for the next request's overlap payload.
  // A layout effect runs before React Query's fetch effect, so a new checklist
  // answer never sends an older preview while still avoiding a render-phase
  // side effect.
  useLayoutEffect(() => {
    if (graphQuery.data) graphPreviewRef.current = graphQuery.data
  }, [graphQuery.data])

  /**
   * Keep local answers aligned with the server graph: honour decisions the
   * server has already saved for this reader/list, and drop answers whose
   * conflict no longer exists after a checklist change.
   */
  useEffect(() => {
    const data = graphQuery.data
    if (!data) return
    setOverlapChoices((current) => {
      const existing = new Set(data.overlaps.map((overlap) => overlap.overlap_id))
      const next: ReadingGraphChoices = {}
      let changed = false
      for (const [overlapId, choice] of Object.entries(current)) {
        if (existing.has(overlapId)) next[overlapId] = choice
        else changed = true
      }
      for (const overlap of data.overlaps) {
        if (!(overlap.overlap_id in next) && overlap.selected_choice !== null) {
          next[overlap.overlap_id] = overlap.selected_choice
          changed = true
        }
      }
      return changed ? next : current
    })
  }, [graphQuery.data])

  const graph = useMemo(
    () => (graphServerPreview ? withLocalChoices(graphServerPreview, overlapChoices) : null),
    [graphServerPreview, overlapChoices],
  )
  const pendingOverlaps = unresolvedOverlaps(graph, overlapChoices)
  const graphLoading =
    selectedSource !== null && preview !== null && (graphQuery.isPending || graphQuery.isFetching) && !graphQuery.isError
  const graphUnavailable = selectedSource !== null && preview !== null && graphQuery.isError
  const graphCycleErrors = graph?.cycle_errors ?? []
  const pendingOverlapNames = pendingOverlaps
    .map((overlap) => readingGraphSeriesLabel(overlap.waiting_series))
    .join(', ')
  const catalogError = browseQuery.isError ? catalogErrorState(browseQuery.error) : null
  const commitError = staleReview
    ? 'This source or its Reading List changed after you reviewed it. Refresh the preview before adding it again.'
    : ambiguousCommit
      ? 'ComicPile did not confirm the saved Reading List in time. Reopen this source to check its linked list before trying again.'
      : commitMissingListId
        ? 'ComicPile completed the save but did not return the Reading List ID. Find it under Reading Lists before trying again.'
        : commitMutation.error &&
          commitSourceId === deepLinkedListId &&
          !isAmbiguousNetworkFailure(commitMutation.error)
        ? errorMessage(commitMutation.error, 'Unable to complete the CBL workflow.')
        : null
  const previewError = previewQuery.error
    ? errorMessage(previewQuery.error, 'Unable to load this CBL source.')
    : null

  /** Move the browser to one folder/search/page position without a preview. */
  const applyBrowseState = (next: {
    folder: string
    query: string
    page: number
    list?: number | null
  }) => {
    const params = new URLSearchParams()
    if (next.folder) params.set('folder', next.folder)
    if (next.query) params.set('q', next.query)
    if (next.page > 1) params.set('page', String(next.page))
    if (next.list) params.set('list', String(next.list))
    setSearchParams(params)
  }

  /** Clear preview-only decisions when the selected source changes. */
  const resetSelectionState = () => {
    setCustomizing(false)
    setConfirmOpen(false)
    setSeriesDecisions({})
    setEntryDecisions({})
    setExpandedGroups({})
    setStaleReview(false)
    setAmbiguousCommit(false)
    setCommitMissingListId(false)
    setOverlapChoices({})
    setGraphDialogOpen(false)
    setGraphDialogContinuesAdd(false)
    // Only a settled mutation is safe to discard; an in-flight commit stays
    // tracked so no second Add can start while the write is still running.
    if (!commitMutation.isPending) commitMutation.reset()
  }

  const search = (event?: FormEvent) => {
    event?.preventDefault()
    if (isCommitting) return
    resetSelectionState()
    applyBrowseState({ folder, query: queryDraft.trim(), page: 1 })
  }

  const clearSearch = () => {
    if (isCommitting) return
    setQueryDraft('')
    resetSelectionState()
    applyBrowseState({ folder, query: '', page: 1 })
  }

  const openFolder = (path: string) => {
    if (isCommitting) return
    resetSelectionState()
    applyBrowseState({ folder: path, query: '', page: 1 })
  }

  const openPage = (nextPage: number) => {
    if (isCommitting) return
    applyBrowseState({ folder, query: submittedQuery, page: nextPage })
  }

  const openSource = (source: CBLSourceListDiscoveryItem) => {
    if (isCommitting) return
    resetSelectionState()
    // Restore the reader's checklist for a source they already reviewed
    // (#4014). The fetched preview re-verifies the saved content hash once it
    // arrives, so a changed source cannot silently apply stale entry overrides.
    const saved = sourceDecisions[source.id]
    if (saved) {
      setSeriesDecisions(saved.series)
      setEntryDecisions(saved.entries)
    }
    applyBrowseState({ folder, query: submittedQuery, page, list: source.id })
    // Re-selecting the source already on screen keeps the same URL, so ask for
    // fresh preview data explicitly instead of trusting the cached copy.
    if (selectedSource?.id === source.id) void previewQuery.refetch()
  }

  const chooseEntry = (entry: CBLAdoptionPreviewEntry, include: boolean) => {
    if (isCommitting) return
    setEntryDecisions((current) => ({
      ...current,
      [String(entry.cbl_entry_id)]: include,
    }))
    commitMutation.reset()
    setAmbiguousCommit(false)
  }

  /**
   * Include or exclude every issue of one Comic Vine volume.
   *
   * The volume decision replaces the per-issue overrides of that volume, so
   * re-checking a volume restores the issues the reader had unchecked and the
   * volume checkbox returns to its tri-state semantics.
   */
  const chooseSeriesGroup = (group: CblSeriesGroup, include: boolean) => {
    if (isCommitting) return
    setSeriesDecisions((current) => ({ ...current, [group.id]: include }))
    setEntryDecisions((current) => {
      const next = { ...current }
      for (const entry of group.entries) {
        delete next[String(entry.cbl_entry_id)]
      }
      return next
    })
    commitMutation.reset()
    setAmbiguousCommit(false)
  }

  const chooseAllSeries = (include: boolean) => {
    if (isCommitting) return
    setSeriesDecisions(Object.fromEntries(seriesGroups.map((series) => [series.id, include])))
    setEntryDecisions({})
    commitMutation.reset()
    setAmbiguousCommit(false)
  }

  const toggleGroup = (groupId: string) => {
    if (isCommitting) return
    setExpandedGroups((current) => ({ ...current, [groupId]: !current[groupId] }))
  }

  /**
   * Record one series-level answer.
   *
   * The answer is scoped to the server's exact volume pair, so it never relaxes
   * another series or a same-titled run. The next graph preview recomputes
   * every blocker from the same evaluator instead of a local guess.
   */
  const chooseOverlap = (overlapId: string, choice: ReadingGraphOverlapChoiceId) => {
    if (isCommitting) return
    setOverlapChoices((current) => ({ ...current, [overlapId]: choice }))
    commitMutation.reset()
    setAmbiguousCommit(false)
  }

  const reviewOverlaps = () => {
    if (isCommitting) return
    setGraphDialogContinuesAdd(false)
    setGraphDialogOpen(true)
  }

  const finishOverlapDialog = () => {
    const continuesAdd = graphDialogContinuesAdd
    setGraphDialogOpen(false)
    setGraphDialogContinuesAdd(false)
    if (continuesAdd && unresolvedOverlaps(graph, overlapChoices).length === 0 && graphCycleErrors.length === 0) {
      setConfirmOpen(true)
    }
  }

  const summary = preview?.summary
  // `unresolved_count` and `awaiting_opt_in_count` are disjoint: the projection
  // moves a skipped entry into `excluded_count`, so subtracting exclusions here
  // would undercount the remaining attention entries.
  const needsAttentionCount =
    (summary?.unresolved_count ?? 0) + (summary?.awaiting_opt_in_count ?? 0)
  const commitBlockedReason = isPreviewing
    ? 'Wait for the preview to finish.'
    : !preview
      ? 'Preview this source before adding it.'
      : staleReview
        ? 'Refresh the preview before adding it.'
        : needsAttentionCount > 0
          ? `${countPhraseWithArticle(needsAttentionCount, 'entry still needs', 'entries still need')} attention before this source can be added.`
          : ownedLink && ownedListQuery.isPending
            ? 'Checking the linked Reading List…'
            : ownedLink && ownedListQuery.isError
              ? 'Check the linked Reading List before updating it.'
              : graphCycleErrors.length > 0
                ? 'Resolve the reading-order loop before adding this source.'
                : graphLoading
                  ? 'Checking the reading graph…'
                  : (summary?.final_adopted_count ?? 0) === 0
                    ? 'Nothing is selected to add.'
                    : null
  const commitBlocked = commitBlockedReason !== null || isCommitting || !preview
  const consequenceLine =
    preview && summary
      ? `${countPhraseWithArticle(preview.total_positions, 'entry', 'entries')} · ${summary.reused_existing_count} already in ComicPile · ${summary.missing_would_create_count} will be added${needsAttentionCount > 0 ? ` · ${countPhraseWithArticle(needsAttentionCount, 'needs attention', 'need attention')}` : ''}`
      : null
  const {
    settledBrowsePage,
    firstShown,
    lastShown,
    resultCountPending,
    resultCountText,
    catalogTotal,
  } = cblBrowseResultState({
    browsePage,
    isPlaceholderData: browseQuery.isPlaceholderData || browseStale,
    isPending: browseQuery.isPending,
    isFetching: browseQuery.isFetching,
    hasCatalogError: catalogError !== null,
  })

  const openConfirm = () => {
    if (!selectedSource || !preview || commitBlocked) return
    if (pendingOverlaps.length > 0) {
      setGraphDialogContinuesAdd(true)
      setGraphDialogOpen(true)
      return
    }
    setConfirmOpen(true)
  }

  const confirmCommit = () => {
    if (!selectedSource || !preview || commitBlocked || pendingOverlaps.length > 0) return
    setConfirmOpen(false)
    setCommitMissingListId(false)
    setCommitSourceId(selectedSource.id)
    const key =
      idempotencyKeys.current[selectedSource.id]
      ?? `${selectedSource.id}:${globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${preview.source.content_hash}`}`
    idempotencyKeys.current[selectedSource.id] = key
    commitMutation.mutate({
      source: selectedSource,
      preview,
      idempotencyKey: key,
      listVersion: ownedListQuery.data?.list_version ?? ownedLink?.listVersion ?? null,
    })
  }

  return (
    <section className="space-y-5" aria-labelledby="cbl-browser-heading">
      <header>
        <h1 id="cbl-browser-heading" className="text-2xl font-black text-[var(--theme-text-primary)]">
          CBL Sources
        </h1>
        <p className="mt-2 max-w-2xl text-sm text-[var(--theme-text-muted)]">
          Browse trusted reading-order sources. Selecting a source is the data entry — preview
          what it would do, then add or update a Reading List you own in one step.
        </p>
      </header>

      <section aria-labelledby="shared-definitions-heading" className="space-y-3 rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div>
            <h2 id="shared-definitions-heading" className="text-base font-black text-[var(--theme-text-primary)]">
              Shared CBL definitions
            </h2>
            <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
              Adopt a shared definition to get its authored reading order as your own Reading List. Your progress, skips, and overlap choices stay personal.
            </p>
          </div>
        </div>
        {definitionMessage && (
          <p role="status" className="text-sm text-[var(--theme-text-primary)]">{definitionMessage}</p>
        )}
        {globalDefsQuery.isPending && (
          <p role="status" className="text-sm text-[var(--theme-text-muted)]">Loading shared definitions…</p>
        )}
        {globalDefsQuery.isError && (
          <div role="alert" className="space-y-2 text-sm text-[var(--theme-error)]">
            <p>Unable to load shared CBL definitions.</p>
            <button type="button" onClick={() => void globalDefsQuery.refetch()} className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]">Try again</button>
          </div>
        )}
        {globalDefsQuery.data && globalDefsQuery.data.definitions.length === 0 && (
          <p className="text-sm text-[var(--theme-text-muted)]">No shared CBL definitions are available yet.</p>
        )}
        {globalDefsQuery.data && globalDefsQuery.data.definitions.length > 0 && (
          <ul className="grid gap-2" aria-label="Shared CBL definitions">
            {globalDefsQuery.data.definitions.map((definition) => {
              const adopted = definition.my_adoption_id !== null && definition.my_custom_cbl_list_id !== null
              const busy = definitionAction?.definitionId === definition.id && (adoptDefinition.isPending || removeDefinitionAdoption.isPending)
              return (
                <li key={definition.id} className="rounded-xl border border-[var(--theme-border)] p-3" data-testid={`global-cbl-definition-${definition.id}`}>
                  <div className="flex flex-wrap items-start justify-between gap-3">
                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-sm font-bold text-[var(--theme-text-primary)]">{definition.name}</span>
                        <span className="rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-[11px] font-bold text-[var(--theme-text-muted)]">
                          {definition.mode === 'strict' ? 'Strict order' : 'Loose order'}
                        </span>
                        {adopted && (
                          <span className="rounded-full border border-[var(--theme-success)] px-2 py-0.5 text-[11px] font-bold text-[var(--theme-success)]" data-testid={`global-cbl-adopted-${definition.id}`}>
                            Adopted
                          </span>
                        )}
                      </div>
                      {definition.description && (
                        <p className="text-xs text-[var(--theme-text-muted)]">{definition.description}</p>
                      )}
                      <p className="text-xs text-[var(--theme-text-dim)]">
                        {definition.entry_count} entries · {definition.adopter_count} {definition.adopter_count === 1 ? 'adopter' : 'adopters'}
                        {adopted && definition.my_unresolved_reference_count > 0
                          ? ` · ${definition.my_unresolved_reference_count} unresolved for you`
                          : ''}
                      </p>
                    </div>
                    <div className="flex flex-wrap items-center gap-2">
                      {adopted && definition.my_custom_cbl_list_id !== null && (
                        <Link to={`/reading-lists/${definition.my_custom_cbl_list_id}`} className="min-h-9 inline-flex items-center rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]">
                          Open my list
                        </Link>
                      )}
                      {adopted && definition.my_adoption_id !== null ? (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => removeDefinitionAdoption.mutate({ definitionId: definition.id, adoptionId: definition.my_adoption_id! })}
                          className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
                        >
                          {busy ? 'Removing…' : 'Remove adoption'}
                        </button>
                      ) : (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => adoptDefinition.mutate(definition.id)}
                          className="min-h-9 rounded-lg bg-[var(--theme-continuity-accent)] px-3 text-xs font-black text-[var(--theme-primary-action-text)] disabled:opacity-50"
                        >
                          {busy ? 'Adopting…' : 'Adopt'}
                        </button>
                      )}
                    </div>
                  </div>
                  <details className="mt-2">
                    <summary className="cursor-pointer text-xs font-bold text-[var(--theme-text-muted)]">Definition details</summary>
                    <div className="mt-2 space-y-1 text-xs text-[var(--theme-text-dim)]">
                      <p>Definition revision {definition.revision.slice(0, 19)}</p>
                      <p>Shared authored fields: name, description, order, checkpoints, gates.</p>
                      <p>Personal fields: skipped entries, overlap choices, read progress, ratings, queue position.</p>
                    </div>
                  </details>
                </li>
              )
            })}
          </ul>
        )}
      </section>

      <form onSubmit={search} className="flex flex-col gap-2 sm:flex-row">
        <label className="sr-only" htmlFor="cbl-browser-search">
          Search source lists
        </label>
        <input
          id="cbl-browser-search"
          value={queryDraft}
          onChange={(event) => setQueryDraft(event.target.value)}
          placeholder="Search source lists"
          maxLength={200}
          disabled={isCommitting}
          className="min-h-11 flex-1 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-[var(--theme-text-primary)] disabled:opacity-50"
        />
        <button
          type="submit"
          disabled={isCommitting}
          className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] disabled:opacity-50"
        >
          Search
        </button>
      </form>

      {deepLinkedListId !== null ? (
        <div className="space-y-4">
          <CblSourceDetailPanel
            listId={deepLinkedListId}
            {...(isObject(location.state) && isString(location.state.from)
              ? {}
              : {
                  backHref: browseHref(folder, submittedQuery, page),
                  // `CblSourceDetailPanel` already prefixes "Back to", so the
                  // label is the destination only — at the root too.
                  backLabel: 'results',
                })}
          />

          {previewError && (
            <p role="alert" className="text-sm text-[var(--theme-danger)]">
              {previewError}
            </p>
          )}

          {staleReview && selectedSource && (
            <button
              type="button"
              disabled={isCommitting}
              onClick={() => {
                setStaleReview(false)
                void previewQuery.refetch()
              }}
              className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
            >
              Refresh preview
            </button>
          )}

          {selectedSource && selectedSourceTitle && (
        <section
          className="space-y-4 rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4"
          aria-labelledby="cbl-preview-heading"
        >
          <CblSourceHeading
            title={selectedSourceTitle}
            preview={preview}
            ownedListId={ownedLink?.listId ?? null}
            ownedListName={ownedListQuery.data?.name ?? null}
            choicesRestored={restoredLinkRef.current !== null}
          />

          {isPreviewing && !preview && (
            <p role="status" className="text-sm text-[var(--theme-text-muted)]">
              Reconciling source…
            </p>
          )}

          {consequenceLine && (
            <p className="text-sm font-bold text-[var(--theme-text-primary)]" role="status">
              {consequenceLine}
            </p>
          )}

          {preview && summary && <CblAdoptionSummary preview={preview} needsAttentionCount={needsAttentionCount} />}

          {needsAttentionCount > 0 && (
            <p className="text-xs text-[var(--theme-warning)]">
              {summary?.unresolved_count
                ? 'Some entries need resolution before this source can be added. '
                : ''}
              {summary?.awaiting_opt_in_count
                ? 'Choose whether to include each missing comic below before adding. '
                : ''}
              {summary?.unresolved_count
                ? 'You can skip individual entries under Customize to adopt the rest.'
                : ''}
            </p>
          )}

          {graphUnavailable && (
            <p role="status" className="text-xs text-[var(--theme-warning)]">
              ComicPile could not load the reading graph, so it cannot check overlapping series
              right now. You can still add this source.{' '}
              <button
                type="button"
                onClick={() => void graphQuery.refetch()}
                className="font-bold underline underline-offset-2"
              >
                Retry graph
              </button>
            </p>
          )}

          {graph && (hasGenuineOverlap(graph) || graphCycleErrors.length > 0) && (
            <ReadingGraphSummary
              preview={graph}
              choices={overlapChoices}
              onReview={reviewOverlaps}
              disabled={isCommitting}
              busy={graphQuery.isFetching}
            />
          )}

          <div className="flex flex-wrap items-start gap-2">
            <div className="space-y-1">
              <button
                type="button"
                onClick={openConfirm}
                disabled={commitBlocked}
                aria-disabled={commitBlocked}
                title={commitBlockedReason ?? undefined}
                className={`min-h-11 rounded-xl px-4 text-sm font-black text-[var(--theme-primary-action-text)] transition-all duration-200 ${
                  commitBlocked
                    ? 'bg-[var(--theme-border)] border border-[var(--theme-border)] text-[var(--theme-text-muted)] cursor-not-allowed'
                    : 'bg-[var(--theme-continuity-accent)] hover:bg-[var(--theme-continuity-accent)]/80'
                }`}
              >
                {isCommitting
                  ? 'Saving Reading List…'
                  : ownedLink
                    ? 'Update this Reading List'
                    : 'Add this reading order'}
              </button>
              {commitBlockedReason && (
                <p className="max-w-xs text-xs text-[var(--theme-text-muted)] flex items-center gap-1">
                  <span className="inline-block w-2 h-2 rounded-full bg-[var(--theme-warning)]"></span>
                  {commitBlockedReason}
                </p>
              )}
              {!commitBlockedReason && pendingOverlaps.length > 0 && (
                <p className="max-w-xs text-xs text-[var(--theme-warning)]">
                  {pendingOverlaps.length === 1
                    ? `Decide how ${pendingOverlapNames} should continue before adding this source.`
                    : `Decide how ${pendingOverlaps.length} overlapping series should continue before adding this source.`}
                </p>
              )}
              {commitError && (
                <p role="alert" className="max-w-md text-sm text-[var(--theme-danger)] font-medium">
                  {commitError}
                </p>
              )}
            </div>
            <button
              type="button"
              onClick={() => setCustomizing((current) => !current)}
              disabled={isCommitting || !preview}
              aria-expanded={customizing}
              className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
            >
              {customizing ? 'Hide customization' : 'Customize'}
            </button>
          </div>

          {customizing && preview && (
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
                      onClick={() => chooseAllSeries(true)}
                      className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                    >
                      Include all
                    </button>
                    <button
                      type="button"
                      disabled={isCommitting}
                      onClick={() => chooseAllSeries(false)}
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
                            onChange={(include) => chooseSeriesGroup(group, include)}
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
                            onClick={() => toggleGroup(group.id)}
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
                                          chooseEntry(entry, event.target.checked)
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
                                        chooseEntry(entry, entry.adoption_decision === 'excluded')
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
          )}
        </section>
      )}
        </div>
      ) : (
        <>
          <p role="status" aria-live="polite" className="min-h-4 text-xs text-[var(--theme-text-muted)]" data-testid="cbl-result-count">{resultCountText}</p>

          {submittedQuery && (
            <div className="flex flex-wrap items-center gap-2 text-xs text-[var(--theme-text-muted)]">
              <span>Searching every shared CBL for “{submittedQuery}”.</span>
              <button
                type="button"
                onClick={clearSearch}
                disabled={isCommitting}
                className="min-h-9 rounded-lg border border-[var(--theme-border)] px-2 font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
              >
                Clear search
              </button>
            </div>
          )}

          {catalogError && (
            <div role="alert" className="space-y-2 text-sm text-[var(--theme-error)]">
              <p>{catalogError.message}</p>
              <button
                type="button"
                onClick={() => {
                  if (catalogError.recover === 'browse-root') {
                    resetSelectionState()
                    applyBrowseState({ folder: '', query: '', page: 1 })
                    return
                  }
                  void browseQuery.refetch()
                }}
                className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
              >
                {catalogError.recover === 'browse-root' ? 'Browse all CBLs' : 'Try again'}
              </button>
            </div>
          )}

          {browseQuery.isPending && (
            <p role="status" className="text-sm text-[var(--theme-text-muted)]">
              Loading the shared CBL catalog…
            </p>
          )}

          {/*
           * The search banner above already names the query; repeating it here
           * showed (and announced) the same sentence twice while loading.
           */}
          {browseStale && (
            <p role="status" className="text-sm text-[var(--theme-text-muted)]">
              {submittedQuery ? 'Loading matching source lists…' : 'Loading the shared CBL catalog…'}
            </p>
          )}

          {browsePage && !catalogError && !browseStale && (
            <div className="space-y-4" data-testid="cbl-browse-results">
              {browsePage.scope === 'folder' && !folder && catalogTotal > 0 && (
                <p
                  role="status"
                  data-testid="cbl-catalog-total"
                  className="text-xs text-[var(--theme-text-muted)]"
                >
                  {catalogTotalLabel(catalogTotal, browsePage.folders.length)}
                </p>
              )}

              {browsePage.scope === 'folder' && (
                <nav aria-label="CBL folder path" className="flex flex-wrap items-center gap-1 text-xs">
                  {browsePage.breadcrumbs.map((crumb, index) => {
                    const isCurrent = index === browsePage.breadcrumbs.length - 1
                    return (
                      <Fragment key={crumb.path || 'root'}>
                        {index > 0 && (
                          <span aria-hidden="true" className="text-[var(--theme-text-dim)]">
                            /
                          </span>
                        )}
                        <button
                          type="button"
                          disabled={isCommitting}
                          onClick={() => openFolder(crumb.path)}
                          aria-current={isCurrent ? 'page' : undefined}
                          className={`min-h-9 rounded-lg px-2 font-bold disabled:opacity-50 ${
                            isCurrent
                              ? 'text-[var(--theme-text-primary)]'
                              : 'text-[var(--theme-continuity-accent)] hover:bg-[var(--theme-bg-hover)]'
                          }`}
                        >
                          {crumb.name}
                        </button>
                      </Fragment>
                    )
                  })}
                </nav>
              )}

              {browsePage.folders.length > 0 && (
                <ul className="grid gap-2 sm:grid-cols-2" aria-label="CBL folders">
                  {browsePage.folders.map((child) => (
                    <li key={child.path}>
                      <button
                        type="button"
                        disabled={isCommitting || browseQuery.isPlaceholderData}
                        onClick={() => openFolder(child.path)}
                        className="w-full rounded-xl border border-[var(--theme-border)] p-3 text-left hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
                      >
                        <span className="block text-sm font-bold text-[var(--theme-text-primary)]">
                          {child.name}
                        </span>
                        <span className="mt-1 block text-xs text-[var(--theme-text-dim)]">
                          {sourceCountLabel(child.total_list_count)}
                          {child.direct_list_count !== child.total_list_count
                            ? ` · ${sourceCountLabel(child.direct_list_count)} here`
                            : ''}
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              )}

              {browsePage.items.length > 0 && (
                <ul className="grid gap-2" aria-label="Source candidates">
                  {browsePage.items.map((source) => {
                    const publicRepo = displayCblRepository(source.source_repository)
                    const title =
                      displayCblSourceTitle(source.name, source.source_path) ??
                      FALLBACK_SOURCE_TITLE
                    const meta = [
                      publicRepo,
                      source.declared_issue_count !== null
                        ? `${source.declared_issue_count} issues`
                        : null,
                    ].filter(Boolean)
                    return (
                      <li key={source.id}>
                        <button
                          type="button"
                          onClick={() => openSource(source)}
                          disabled={isCommitting || browseQuery.isPlaceholderData}
                          className="w-full rounded-xl border border-[var(--theme-border)] p-3 text-left hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
                        >
                          <span className="block text-sm font-bold text-[var(--theme-text-primary)]">
                            {title}
                          </span>
                          {meta.length > 0 && (
                            <span className="mt-1 block text-xs text-[var(--theme-text-dim)]">
                              {meta.join(' · ')}
                            </span>
                          )}
                        </button>
                      </li>
                    )
                  })}
                </ul>
              )}

              {browsePage.items.length === 0 && browsePage.folders.length === 0 && (
                <p className="text-sm text-[var(--theme-text-muted)]">
                  {browsePage.scope === 'search'
                    ? 'No matching source lists found.'
                    : browsePage.folder
                      ? 'No CBL sources in this folder.'
                      : 'No shared CBL sources are available yet.'}
                </p>
              )}

              {settledBrowsePage && settledBrowsePage.items.length === 0 && settledBrowsePage.total > 0 && (
                <p className="text-sm text-[var(--theme-text-muted)]">
                  No sources on page {settledBrowsePage.page} of {Math.max(settledBrowsePage.total_pages, 1)}.
                </p>
              )}

              {browsePage.total > 0 && (
                <CblBrowsePagination
                  settledBrowsePage={settledBrowsePage}
                  firstShown={firstShown}
                  lastShown={lastShown}
                  resultCountPending={resultCountPending}
                  requestedPage={page}
                  isCommitting={isCommitting}
                  onOpenPage={openPage}
                />
              )}
            </div>
          )}
        </>
      )}

      {graph && (
        <ReadingGraphOverlapDialog
          isOpen={graphDialogOpen}
          preview={graph}
          choices={overlapChoices}
          onChoose={chooseOverlap}
          onClose={() => {
            setGraphDialogOpen(false)
            setGraphDialogContinuesAdd(false)
          }}
          onDone={finishOverlapDialog}
          busy={graphQuery.isFetching}
        />
      )}

      <CblAdoptionConfirmModal
        isOpen={confirmOpen}
        listId={ownedLink?.listId ?? null}
        listName={ownedListQuery.data?.name ?? null}
        sourceTitle={selectedSourceTitle}
        consequenceLine={consequenceLine}
        beforeLine={
          ownedLink
            ? `Reading List #${ownedLink.listId} · ${ownedListQuery.data?.issue_count ?? 'saved'} issues`
            : 'No Reading List has been created for this source yet.'
        }
        afterLine={
          summary
            ? `${summary.final_adopted_count} issues in the owned Reading List · read status, ratings and manual entries preserved`
            : null
        }
        onClose={() => setConfirmOpen(false)}
        onConfirm={confirmCommit}
      />

    </section>
  )
}
