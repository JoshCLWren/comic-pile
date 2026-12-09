import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { rollApi } from '../services/api-roll'
import { refreshRollScopedState } from './rollMutationReconciliation'
import { isAmbiguousNetworkFailure } from './ambiguousNetworkFailure'
import { getApiErrorDetail } from '../utils/apiError'

interface RollPrerequisiteSwitchState {
  isPending: boolean
  errorMessage: string | null
  switchIssue: (issueId: number) => Promise<void>
}

/**
 * Accept a readable prerequisite for a blocked pending roll (#6496). The
 * switch itself is the scoped `POST /v2/roll/switch-prerequisite` command;
 * the offer client seeds the browser-owned pending selection with the
 * accepted target, and recovery guidance refreshes through the scoped Roll
 * resources (die-state, eligible ids, cards) plus dependency diagnostics.
 */
export function useRollPrerequisiteSwitch(): RollPrerequisiteSwitchState {
  const [errorMessage, setErrorMessage] = useState<string | null>(null)
  const queryClient = useQueryClient()

  const mutation = useMutation({
    mutationFn: async (issueId: number) => {
      setErrorMessage(null)
      try {
        await rollApi.switchPrerequisite({ node_type: 'issue', node_id: issueId })
        try {
          await refreshRollScopedState(queryClient)
        } catch {
          setErrorMessage(
            'The roll switched, but ComicPile could not refresh its recovery guidance. The new reading target may already be active.',
          )
        }
      } catch (error) {
        const ambiguous = isAmbiguousNetworkFailure(error)
        const switchFailure = getApiErrorDetail(error)
        try {
          await refreshRollScopedState(queryClient)
          setErrorMessage(
            ambiguous
              ? 'ComicPile could not confirm whether the roll switched. Recovery guidance has been refreshed.'
              : `${switchFailure}. Recovery guidance has been refreshed.`,
          )
        } catch {
          setErrorMessage(
            ambiguous
              ? 'ComicPile could not confirm whether the roll switched or refresh recovery guidance. Check the current Roll before trying again.'
              : `${switchFailure}. ComicPile also could not refresh recovery guidance.`,
          )
        }
      }
    },
  })

  return {
    isPending: mutation.isPending,
    errorMessage,
    switchIssue: (issueId: number) => mutation.mutateAsync(issueId),
  }
}
