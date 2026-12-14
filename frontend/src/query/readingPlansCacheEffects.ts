import type { QueryClient } from '@tanstack/react-query'
import type { ContinuityPlan } from '../services/api-continuity-plans'
import { queryKeys } from './queryKeys'
import { notifyReadingPlansChanged } from './crossTabDataSync'
import { invalidateAfterQueueMovement } from './cacheEffects'

/**
 * Reading plans cache effects (#6897). Moved out of the central
 * cacheEffects.ts so readingPlans changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/** Remove session-owned data and cancel queries before another account can read it. */
export async function invalidateReadingPlans(client: QueryClient): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.readingPlans.all })
  // Plan create/update/delete recompiles eligibility rules that Roll/Queue/session consume.
  await invalidateAfterQueueMovement(client)
}

/**
 * Refresh the plan surfaces after another tab committed a plan create,
 * update, or delete (#5686).
 *
 * Scoped to the plan queries this tab left stale: the writing tab already ran
 * the full eligibility refresh in its own mutation path, and a reader who is
 * only looking at the plans list must not pay Queue/Roll/session refetches for
 * a write it did not make.
 */
export async function invalidateReadingPlansAfterCrossTabChange(
  client: QueryClient,
): Promise<void> {
  // Invalidation alone can reuse a data-less initial request that started before
  // the remote commit. Cancel it first so every notice causes a fresh request.
  await client.cancelQueries({ queryKey: queryKeys.readingPlans.all })
  await client.invalidateQueries({ queryKey: queryKeys.readingPlans.all })
}

/**
 * Refresh every surface a release-source follow or toggle rewrites.
 *
 * Both the create (follow) and enable/disable mutations invalidate the same
 * reader-view and release-source list prefixes, so they share this helper
 * instead of duplicating `invalidateQueries` calls in each hook.
 */
export async function invalidateReadingPlanReleaseSources(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({
      queryKey: queryKeys.readingPlans.reader(0).slice(0, 2),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.readingPlans.releaseSources(0).slice(0, 2),
    }),
  ])
}

export async function invalidateReadingPlanReader(
  client: QueryClient,
  planId: number,
): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.readingPlans.reader(planId) })
}

/**
 * Apply a committed reading plan to the cache and refresh dependent queries.
 * Centralizes the pattern used in useReadingPlans.ts useSaveReadingPlan and
 * CustomCBLBuilder.tsx apply mutation.
 */
export async function applyCommittedReadingPlan(
  client: QueryClient,
  plan: ContinuityPlan,
): Promise<void> {
  client.setQueryData(queryKeys.readingPlans.detail(plan.id), plan)
  // Other open tabs hold their own plan-list cache. Publish before awaiting
  // local refetches so a slow request cannot delay their reconciliation.
  notifyReadingPlansChanged()
  await client.invalidateQueries({
    queryKey: queryKeys.readingPlans.list(),
    exact: true,
  })
  await client.invalidateQueries({
    queryKey: queryKeys.readingPlans.reader(plan.id),
  })
  await invalidateAfterQueueMovement(client)
}

/**
 * @deprecated Use `applyCommittedReadingPlan` instead.
 */
export async function applyCommittedReadingPlanUpdate(
  client: QueryClient,
  plan: ContinuityPlan,
): Promise<void> {
  return applyCommittedReadingPlan(client, plan)
}