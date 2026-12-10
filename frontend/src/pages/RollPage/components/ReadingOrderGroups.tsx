import { useContext } from 'react'
import { CrossoverTags } from '../../../components/CrossoverTags'
import { AuthContext } from '../../../contexts/AuthContext'
import { useDependencyGroups } from '../../../hooks/useDependencyGroups'
import { useRollPrerequisiteSwitch } from '../../../hooks/useRollPrerequisiteSwitch'
import { useRollPendingSelection } from '../../../state/rollPendingSelection'
import type { RollRecoveryPrerequisite } from '../../../types/rollBootstrap'
import { getApiErrorDetail } from '../../../utils/apiError'
import { readingContextType } from '../readingContextTypography'
import { useRollRecovery } from '../useRollRecovery'
import { RollRecoveryCard } from './RollRecoveryCard'

interface ReadingOrderGroupsProps {
  threadId: number | null | undefined
  className?: string
}

export function ReadingOrderGroups({ threadId, className }: ReadingOrderGroupsProps) {
  const { groups, isLoading, error } = useDependencyGroups(threadId)
  const auth = useContext(AuthContext)
  const selection = useRollPendingSelection(auth?.user?.id ?? null)
  const {
    recovery,
    isLoading: isRecoveryLoading,
    error: recoveryError,
  } = useRollRecovery(threadId, selection)
  const {
    isPending: isSwitching,
    errorMessage: switchError,
    switchIssue,
  } = useRollPrerequisiteSwitch()

  if (threadId == null) return null

  const handleReadNow = async (prerequisite: RollRecoveryPrerequisite) => {
    if (prerequisite.node_type !== 'issue') return
    await switchIssue(prerequisite.node_id)
  }

  const recoveryCard = recovery || isRecoveryLoading || recoveryError ? (
    <RollRecoveryCard
      recovery={recovery}
      onReadNow={handleReadNow}
      isPending={isSwitching}
      isLoading={isRecoveryLoading}
      errorMessage={switchError ?? (recoveryError ? getApiErrorDetail(recoveryError) : null)}
    />
  ) : null

  if (isLoading) {
    return (
      <div className={className}>
        <>
          {recoveryCard}
          <div className="text-center" role="status" aria-live="polite">
            <span
              className="font-bold uppercase tracking-wider text-[var(--theme-text-muted)]"
              style={readingContextType('statLabel')}
            >
              Loading crossovers…
            </span>
          </div>
        </>
      </div>
    )
  }

  if (error) {
    return (
      <div className={className}>
        <>
          {recoveryCard}
          <p className="text-center font-bold text-[var(--theme-error)]" style={readingContextType('bodyCopy')} role="alert">
            Unable to load crossovers.
          </p>
        </>
      </div>
    )
  }

  if (groups.length === 0) {
    return recoveryCard ? (
      <div className={className}>
        {recoveryCard}
      </div>
    ) : null
  }

  return (
    <div className={className}>
      <>
        {recoveryCard}
        <section aria-labelledby="crossovers-heading" className="space-y-2 text-center">
          <h3
            id="crossovers-heading"
            className="font-bold uppercase tracking-[0.14em] text-[var(--theme-text-muted)]"
            style={readingContextType('statLabel')}
          >
            Crossover events
          </h3>
          <CrossoverTags groups={groups} align="center" label="Crossover memberships" />
        </section>
      </>
    </div>
  )
}
