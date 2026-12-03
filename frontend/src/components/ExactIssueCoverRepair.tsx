import ComicVineMetadataStatus from './ComicVineMetadataStatus'
import { useExactIssueCoverRefresh } from '../hooks/useExactIssueCoverRefresh'

interface ExactIssueCoverRepairProps {
  issueId: number | null
  identity: string | number | null
  enabled: boolean
  refetchIssue?: () => Promise<unknown>
  testId: string
  buttonTestId: string
  className?: string
  buttonClassName: string
  buttonLabel?: string
  buttonAriaLabel?: string
}

/**
 * One explicit, exact-ID cover/details repair for an already-correctly-mapped
 * issue (#6203). It never removes the mapping or enters the remap dialog, and
 * it reports provider failure as a retryable exact-issue outcome.
 */
export default function ExactIssueCoverRepair({
  issueId,
  identity,
  enabled,
  refetchIssue,
  testId,
  buttonTestId,
  className,
  buttonClassName,
  buttonLabel = 'Refresh cover',
  buttonAriaLabel,
}: ExactIssueCoverRepairProps) {
  const state = useExactIssueCoverRefresh({ issueId, identity, enabled, refetchIssue })
  if (!enabled) return null

  return (
    <div className={className} data-testid={testId}>
      {state.presentation == null && (
        <button
          type="button"
          onClick={() => void state.retry()}
          disabled={state.isHydrating}
          data-testid={buttonTestId}
          aria-label={buttonAriaLabel ?? `${buttonLabel} via the confirmed ComicVine issue`}
          className={buttonClassName}
        >
          {state.isHydrating ? 'Refreshing…' : buttonLabel}
        </button>
      )}
      <ComicVineMetadataStatus state={state} />
    </div>
  )
}
