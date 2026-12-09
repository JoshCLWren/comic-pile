import { useContext, useState } from 'react'
import { useMutation, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { AuthContext } from '../contexts/AuthContext'
import { queryKeys } from '../query/queryKeys'
import { isAmbiguousNetworkFailure } from './rollMutationReconciliation'
import { rollBootstrapApi } from '../services/rollBootstrapApi'
import {
  readRollPendingSelection,
  writeRollPendingSelection,
  type RollPendingUserId,
} from '../state/rollPendingSelection'
import type { RollPrerequisiteSwitchResponse } from '../types/rollBootstrap'
import { getApiErrorDetail } from '../utils/apiError'

interface RollPrerequisiteSwitchState {
  isPending: boolean
  errorMessage: string | null
  switchIssue: (issueId: number) => Promise<void>
}

/**
 * Refresh the scoped Roll reads that can change after a prerequisite switch.
 *
 * This deliberately spans the canonical dependency diagnostics and the scoped
 * Roll resources, never the Roll Bootstrap aggregate: the recovery card is
 * built from dependency edges, and the die/pool/cards are the real Roll state
 * the switch moves.
 */
async function refreshRecoveryGuidance(queryClient: QueryClient): Promise<void> {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.roll.dieState(), exact: true }),
    queryClient.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
    queryClient.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
    queryClient.invalidateQueries({ queryKey: queryKeys.roll.lastRead() }),
    queryClient.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
  ])
}

/**
 * Move the browser-owned pending selection to the accepted prerequisite.
 *
 * The switch response is the authoritative target; the previous selection only
 * contributes display fields the switch does not return (result, progress).
 * A `changed: false` response means the server already pointed there, so the
 * stored selection is left untouched.
 */
function seedPendingFromSwitch(
  userId: RollPendingUserId,
  response: RollPrerequisiteSwitchResponse,
): void {
  if (!response.changed) return
  const previous = readRollPendingSelection(userId)
  writeRollPendingSelection(userId, {
    threadId: response.target_thread_id,
    issueId: response.target_issue_id,
    title: response.target_thread_title,
    issueNumber: response.target_issue_number,
    result: previous?.result ?? null,
    issuesRemaining: previous?.issuesRemaining ?? 0,
    queuePosition: previous?.queuePosition ?? 0,
    totalIssues: previous?.totalIssues ?? null,
    readingProgress: previous?.readingProgress ?? null,
    issueNumberAlias: previous?.issueNumberAlias ?? null,
    providerIssueNumber: previous?.providerIssueNumber ?? null,
    nextIssueId: previous?.nextIssueId ?? null,
    nextIssueNumber: previous?.nextIssueNumber ?? null,
    explanation: previous?.explanation ?? null,
  })
}

/**
 * Accept one readable prerequisite for a blocked pending roll (#6496).
 *
 * The command itself is the scoped `POST /v2/roll/switch-prerequisite`; after
 * it succeeds the browser-owned pending selection follows the target and only
 * scoped Roll/dependency reads are refreshed. A failure still refreshes that
 * guidance so the card never keeps a stale prerequisite.
 */
export function useRollPrerequisiteSwitch(): RollPrerequisiteSwitchState {
  const [errorMessage, setErrorMessage] = useState<string | null>(null)
  const queryClient = useQueryClient()
  const auth = useContext(AuthContext)
  const userId = auth?.user?.id ?? null

  const mutation = useMutation({
    mutationFn: async (issueId: number) => {
      setErrorMessage(null)
      try {
        const response = await rollBootstrapApi.switchPrerequisite({
          node_type: 'issue',
          node_id: issueId,
        })
        seedPendingFromSwitch(userId, response)
        try {
          await refreshRecoveryGuidance(queryClient)
        } catch {
          setErrorMessage(
            'The roll switched, but ComicPile could not refresh its recovery guidance. The new reading target may already be active.',
          )
        }
      } catch (error) {
        const ambiguous = isAmbiguousNetworkFailure(error)
        const switchFailure = getApiErrorDetail(error)
        try {
          await refreshRecoveryGuidance(queryClient)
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
