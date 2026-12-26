import { useState } from 'react'
import OverflowMenu, { type OverflowMenuItem } from '../../../components/OverflowMenu'
import { RemoveComicMappingDialog } from '../../../components/RemoveComicMappingDialog'
import RemoveThreadDialog from '../../QueuePage/RemoveThreadDialog'
import { useStopReadingDialog } from '../../../hooks/useStopReadingDialog'
import { useExcludeThread } from '../../../hooks/useThread'
import { useExactIssueCoverRefresh } from '../../../hooks/useExactIssueCoverRefresh'
import type { UseComicIssueMapping } from '../../../hooks/useComicIssueMapping'
import { getApiErrorDetail } from '../../../utils/apiError'
import { rollUtilityActionClass } from '../actionClasses'
import type { RatingThread } from '../types'

interface Props {
  thread: RatingThread; issueId?: number | null; issueNumber: string | null
  mapping: UseComicIssueMapping; identityUrl: string | null; correctionItems: OverflowMenuItem[]
  onEditTags: () => void; onOpenOverride?: () => void; onRemoved?: () => void
  coverMissing: boolean
}

/** Uses the offered issue's existing identity and correction workflow; never the live die. */
export function OfferManageMenu({ thread, issueId, issueNumber, mapping, identityUrl, correctionItems,
  onEditTags, onOpenOverride, onRemoved, coverMissing }: Props) {
  const [removing, setRemoving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const exclude = useExcludeThread()
  const stop = useStopReadingDialog(onRemoved)
  const missingCover = mapping.isMapped && coverMissing && issueId != null
  const refresh = useExactIssueCoverRefresh({ issueId: issueId ?? null,
    identity: mapping.identity?.comicvine_issue_id ?? null, enabled: missingCover })
  const items: OverflowMenuItem[] = []
  if (identityUrl) items.push({ key: 'provider', label: 'ComicVine #' + mapping.identity?.comicvine_issue_id,
    href: identityUrl })
  if (issueId != null) {
    if (mapping.isError) items.push({ key: 'retry', label: 'Retry ComicVine match', onSelect: () => { void mapping.fetchIdentity() } })
    if (!mapping.isLoading) items.push({ key: 'map',
      label: mapping.isMapped ? 'Change ComicVine match' : mapping.isAmbiguous ? 'Review ComicVine match' : 'Match comic',
      onSelect: () => mapping.openMappingDialog(mapping.isMapped ? 'replace' : 'confirm') })
    items.push({ key: 'edit-tags', label: 'Edit tags', onSelect: onEditTags })
    if (mapping.isMapped) items.push({ key: 'unlink', label: 'Remove ComicVine match', destructive: true,
      onSelect: mapping.openRemoveDialog })
    if (missingCover) items.push({ key: 'cover', label: refresh.canRetry ? 'Retry cover refresh' : 'Refresh cover',
      description: refresh.message ?? undefined,
      disabled: refresh.isHydrating || refresh.retryLocked || (refresh.presentation != null && !refresh.canRetry),
      onSelect: () => { void refresh.retry() } })
  }
  items.push(...correctionItems.filter(item => item.key === 'fix-issue-number' || item.key === 'map-series'))
  items.push({ key: 'remove-queue', label: 'Remove from My Comics', destructive: true,
    onSelect: () => { setError(null); setRemoving(true) } },
  { key: 'stop', label: 'Stop reading this series', destructive: true,
    onSelect: () => stop.start(thread.id, thread.title) })
  if (onOpenOverride) items.push({ key: 'pick', label: 'Pick manually', onSelect: onOpenOverride })

  async function confirmRemoval() {
    try { await exclude.mutate(thread.id); setRemoving(false); onRemoved?.() }
    catch (err) { setError(getApiErrorDetail(err)) }
  }

  return <>
    <OverflowMenu label="Manage" items={items} triggerTestId="roll-manage-menu"
      triggerClassName={rollUtilityActionClass() + ' min-h-11'}
      triggerContent={<>Manage <span aria-hidden="true">⋯</span></>} />
    <RemoveThreadDialog thread={removing ? thread : null} isPending={exclude.isPending} error={error}
      onCancel={() => { if (!exclude.isPending) setRemoving(false) }} onConfirm={() => { void confirmRemoval() }} />
    <RemoveComicMappingDialog mapping={mapping} issueLabel={issueNumber ? 'issue #' + issueNumber : 'this issue'} />
    {stop.dialog}
  </>
}
