import { useContext } from 'react'
import { AuthContext } from '../../../contexts/AuthContext'
import { useRollPrerequisiteSwitch } from '../../../hooks/useRollPrerequisiteSwitch'
import { useRollPendingSelection } from '../../../state/rollPendingSelection'
import type { RollRecoveryPrerequisite } from '../../../types/roll'
import { getApiErrorDetail } from '../../../utils/apiError'
import { useRollRecovery } from '../useRollRecovery'
import { RollRecoveryCard } from './RollRecoveryCard'

interface ReadingOrderGroupsProps {
  threadId: number | null | undefined
  className?: string
}

export function ReadingOrderGroups({ threadId, className }: ReadingOrderGroupsProps) {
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

  return recoveryCard ? <div className={className}>{recoveryCard}</div> : null
}
