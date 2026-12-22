import { useEffect, useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import Modal from '../Modal'
import { CblAdoptionConfirmModal } from '../CblAdoptionConfirmModal'
import { CblAdoptionRelationships } from '../CblAdoptionRelationships'
import { useCblSourceRelationships } from '../../hooks/useCblSourceRelationships'
import { readerDescription, sharedDefinitionTitle } from '../../utils/cblSourceDisplay'
import { exactReadingListMatch } from '../../utils/cblSourceRelationships'
import { adoptionErrorMessage, adoptionFailureKind } from '../../utils/cblAdoptionErrors'
import { getApiErrorCode, getApiErrorStatus } from '../../utils/apiError'
import {
  customCBLApi,
  unresolvedDefinitionEntryId,
  type DefinitionSummary,
  type SharedDefinition,
} from '../../services/api-custom-cbl'
import { queryKeys } from '../../query/queryKeys'
import { action } from './sharedDefinitionQueries'
import {
  livePersonalListId,
  sharedDefinitionRelationship,
  sharedOrderModeLabel,
} from './sharedDefinitionDisplay'

const primaryLink = 'inline-flex min-h-11 shrink-0 items-center justify-center rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]'
const primaryButton = 'min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] disabled:opacity-50'
const duplicateSourceMessage = 'This source is already in your Reading Lists.'

function sourcePreviewHref(position: string | undefined, sourceId: number): string {
  const base = position?.trim() || '/reading-lists?view=discover'
  return `${base}${base.includes('?') ? '&' : '?'}list=${sourceId}`
}

function entryLabel(
  entry: SharedDefinition['entries'][number],
  unresolved: SharedDefinition['unresolved_references'],
): string {
  const reference = unresolved.find(
    (item) =>
      unresolvedDefinitionEntryId(item) === entry.id || item.position === entry.position,
  )
  const base = reference
    ? `Unresolved: ${reference.series_name ?? 'Issue'} #${reference.issue_number ?? entry.position + 1}`
    : `Issue ${entry.position + 1}`
  const parts = [base]
  if (entry.is_checkpoint) parts.push('Checkpoint')
  if (entry.gate === 'hold') parts.push('Hold')
  if (entry.gate === 'after_previous') parts.push('Waits for previous issue')
  return parts.join(' · ')
}

function adoptFailureMessage(error: unknown): string {
  if (error instanceof Error) {
    return adoptionErrorMessage(error, 'Could not add this order. Try again.')
  }
  return 'Could not add this order. Try again.'
}

interface SharedDefinitionPreviewModalProps {
  item: DefinitionSummary
  position?: string
  addedListId: number | null
  isAdopting: boolean
  adoptError: unknown
  onAdopt: (item: DefinitionSummary) => void
  onClose: () => void
  onRefresh: () => void
}

/**
 * Read-only preview of one shared Reading List order (#7356).
 *
 * Opening, cancelling and Escape never write. The final confirmation is the
 * only write, and the Add action stays hidden while the definition detail or
 * the reader's source relationships are still resolving or failed.
 */
export function SharedDefinitionPreviewModal({
  item,
  position,
  addedListId,
  isAdopting,
  adoptError,
  onAdopt,
  onClose,
  onRefresh,
}: SharedDefinitionPreviewModalProps) {
  const [confirmOpen, setConfirmOpen] = useState(false)
  const submittingRef = useRef(false)
  useEffect(() => {
    if (!isAdopting) submittingRef.current = false
  }, [isAdopting])
  useEffect(() => {
    if (addedListId !== null) setConfirmOpen(false)
  }, [addedListId])

  const detailQuery = useQuery({
    queryKey: queryKeys.customCBLs.definition(item.id),
    queryFn: () => customCBLApi.definition(item.id),
    staleTime: 0,
    retry: false,
  })
  const detail = detailQuery.data
  const relationship = detail ? sharedDefinitionRelationship(detail) : null
  const sourceId =
    detail && relationship?.kind === 'unfollowed'
      ? livePersonalListId(detail.source_cbl_source_list_id)
      : null
  const relationshipsQuery = useCblSourceRelationships(sourceId)
  const exactRelationship = exactReadingListMatch(
    relationshipsQuery.data?.relationships ?? [],
  )
  const checkingRelationships =
    sourceId !== null && (relationshipsQuery.isPending || relationshipsQuery.isFetching)

  const titleParts = sharedDefinitionTitle(detail?.name?.trim() ? detail : item)
  const title = titleParts.title.trim() || 'Shared Reading List'
  const context = titleParts.context
  const description = readerDescription(detail?.description)
  const mode = sharedOrderModeLabel(detail?.mode ?? item.mode)
  const entryCount = detail?.entry_count ?? item.entry_count
  const issueCountLabel = `${entryCount} ${entryCount === 1 ? 'issue' : 'issues'}`
  const unresolved = detail?.unresolved_references ?? []
  const duplicateSource =
    adoptError != null &&
    getApiErrorStatus(adoptError) === 409 &&
    getApiErrorCode(adoptError) === 'duplicate_source'
  const errorKind = adoptError == null ? null : adoptionFailureKind(adoptError)
  const adoptErrorText =
    adoptError == null
      ? null
      : errorKind === 'ambiguous'
        ? 'Could not confirm whether this order was added. Refresh the shared lists to check before trying again.'
        : duplicateSource
          ? duplicateSourceMessage
          : adoptFailureMessage(adoptError)

  const openConfirm = () => {
    if (isAdopting || submittingRef.current) return
    setConfirmOpen(true)
  }
  const confirmAdopt = () => {
    if (isAdopting || submittingRef.current) return
    submittingRef.current = true
    setConfirmOpen(false)
    onAdopt(item)
  }

  return (
    <Modal
      isOpen
      title={title}
      onClose={onClose}
      closeDisabled={isAdopting}
      size="large"
      data-testid="shared-definition-preview"
    >
      <div className="space-y-4">
        <p className="text-sm text-[var(--theme-text-muted)]">
          {mode} · {issueCountLabel}
        </p>
        {context && <p className="text-sm text-[var(--theme-text-muted)]">{context}</p>}
        {description && (
          <p className="text-sm text-[var(--theme-text-muted)]">{description}</p>
        )}

        {unresolved.length > 0 && (
          <section
            aria-label="Unresolved items"
            className="space-y-1 rounded-xl border border-[var(--theme-warning)] p-3 text-sm"
          >
            <h3 className="font-bold text-[var(--theme-warning)]">
              {unresolved.length} unresolved {unresolved.length === 1 ? 'item' : 'items'}
            </h3>
            <ul className="list-disc space-y-1 pl-5 text-[var(--theme-text-muted)]">
              {unresolved.map((reference) => (
                <li key={reference.id}>
                  Issue {reference.position + 1}: {reference.series_name ?? 'Issue'} #
                  {reference.issue_number ?? '?'} could not be mapped yet.
                </li>
              ))}
            </ul>
            <p className="text-xs text-[var(--theme-text-muted)]">
              You can still add this order. Unresolved items stay pending until they match
              your comics.
            </p>
          </section>
        )}

        {addedListId !== null ? (
          <div className="space-y-2">
            <p role="status" className="text-sm font-bold text-[var(--theme-success)]">
              Added to Following
            </p>
            <Link className={primaryLink} to={`/reading-lists/${addedListId}`}>
              Open my list
            </Link>
          </div>
        ) : detailQuery.isPending ? (
          <p role="status" className="text-sm text-[var(--theme-text-muted)]">
            Loading order…
          </p>
        ) : detailQuery.isError ? (
          <div role="alert" className="space-y-2 text-sm text-[var(--theme-error)]">
            <p>Could not load this shared order.</p>
            <button type="button" className={action} onClick={() => void detailQuery.refetch()}>
              Retry
            </button>
          </div>
        ) : detail && relationship ? (
          relationship.kind === 'following' ? (
            <div className="space-y-2">
              <p className="text-sm font-bold">Following</p>
              {relationship.personalListId !== null && (
                <Link className={primaryLink} to={`/reading-lists/${relationship.personalListId}`}>
                  Open my list
                </Link>
              )}
            </div>
          ) :           relationship.kind === 'authored' ? (
            <div className="space-y-2">
              <p className="text-sm font-bold">Created by you</p>
              {relationship.personalListId !== null && (
                <Link className={primaryLink} to={`/reading-lists/${relationship.personalListId}`}>
                  Open my list
                </Link>
              )}
            </div>
          ) : relationship.kind === 'unresolved' ? (
            <p role="status" className="text-sm text-[var(--theme-text-muted)]">
              Checking your Reading Lists…
            </p>
          ) : checkingRelationships ? (
            <p role="status" className="text-sm text-[var(--theme-text-muted)]">
              Checking your Reading Lists…
            </p>
          ) : relationshipsQuery.isError ? (
            <div role="alert" className="space-y-2 text-sm text-[var(--theme-error)]">
              <p>Could not check your Reading Lists right now.</p>
              <button
                type="button"
                className={action}
                onClick={() => void relationshipsQuery.refetch()}
              >
                Retry
              </button>
            </div>
          ) : exactRelationship ? (
            <div className="space-y-2">
              <Link
                className={primaryLink}
                to={`/reading-lists/${exactRelationship.reading_list_id}`}
              >
                Open existing Reading List
              </Link>
              <p className="max-w-md text-xs text-[var(--theme-text-muted)]">
                {exactRelationship.reading_list_name
                  ? `Exact match for “${exactRelationship.reading_list_name}”.`
                  : 'Exact match for your existing Reading List.'}{' '}
                Your saved customization and reading history stay in that list, so no new list
                is created.
              </p>
              {sourceId !== null && (
                <Link
                  to={sourcePreviewHref(position, sourceId)}
                  className="text-xs font-bold text-[var(--theme-continuity-accent)] underline underline-offset-2"
                >
                  Compare with the original source
                </Link>
              )}
            </div>
          ) : (
            <div className="space-y-2">
              <button
                type="button"
                onClick={openConfirm}
                disabled={isAdopting}
                aria-busy={isAdopting}
                className={primaryButton}
              >
                {isAdopting ? 'Adding…' : 'Add to my reading lists'}
              </button>
              {adoptErrorText && (
                <div role="alert" className="space-y-2 text-sm text-[var(--theme-danger)]">
                  <p>{adoptErrorText}</p>
                  {errorKind === 'ambiguous' && (
                    <button type="button" className={action} onClick={onRefresh}>
                      Refresh shared lists
                    </button>
                  )}
                </div>
              )}
            </div>
          )
        ) : null}

        {detail && relationship?.kind === 'unfollowed' && relationshipsQuery.isSuccess && (
          <CblAdoptionRelationships relationships={relationshipsQuery.data?.relationships ?? []} />
        )}

        {detail && (
          <section aria-label="Shared order" className="space-y-2">
            <h3 className="text-sm font-bold text-[var(--theme-text-primary)]">Order</h3>
            {detail.entries.length === 0 ? (
              <p className="text-sm text-[var(--theme-text-muted)]">This order has no issues yet.</p>
            ) : (
              <ol className="list-decimal space-y-1 pl-6 text-sm text-[var(--theme-text-primary)]">
                {detail.entries.map((entry) => (
                  <li key={entry.id}>{entryLabel(entry, unresolved)}</li>
                ))}
              </ol>
            )}
          </section>
        )}
      </div>

      <CblAdoptionConfirmModal
        isOpen={confirmOpen}
        listId={null}
        listName={null}
        sourceTitle={title}
        consequenceLine={`${mode} · ${issueCountLabel}`}
        beforeLine="No Reading List has been created for this order yet."
        afterLine={`${issueCountLabel} in the owned Reading List`}
        onClose={() => {
          if (!isAdopting) setConfirmOpen(false)
        }}
        onConfirm={confirmAdopt}
      />
    </Modal>
  )
}
