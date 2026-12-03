import { useCallback, useEffect, useRef, useState } from 'react'
import type {
  ComicVineHydrationOutcome,
} from '../services/api-comicvine'
import { comicVineApi } from '../services/api-comicvine'
import { queryClient } from '../query/queryClient'
import { invalidateComicVineHydrationProjections } from '../query/cacheEffects'
import type {
  ComicVineMetadataHydrationState,
  ComicVineMetadataPresentation,
} from './useComicVineMetadataHydration'

interface RefreshDetails {
  presentation: ComicVineMetadataPresentation
  message: string
  retryable: boolean
}

interface RefreshOutcome {
  details: RefreshDetails
  message: string
  retryAfterSeconds: number | null
}

const FAILED: RefreshDetails = {
  presentation: 'failed',
  message: 'Could not refresh this comic. Your mapping is safe — try again.',
  retryable: true,
}

/**
 * Cover-and-details repair reuses the exact synchronous `metadata:refresh`
 * contract (#5840) but describes this standalone surface honestly: refreshing
 * one already-confirmed issue never changes identity, reads, ratings, queue,
 * die or sibling mappings (#6203). A provider or persistence failure keeps the
 * existing confirmed identity and always offers a truthful Retry.
 */
const OUTCOME_DETAILS: Record<ComicVineHydrationOutcome, RefreshDetails> = {
  complete: {
    presentation: 'complete',
    message: 'ComicVine details refreshed.',
    retryable: false,
  },
  no_credits: {
    presentation: 'no_credits',
    message: 'ComicVine details refreshed; no creator credits were available.',
    retryable: false,
  },
  not_confirmed: {
    presentation: 'not_confirmed',
    message: 'This comic has no confirmed ComicVine issue. Map it again to refresh.',
    retryable: false,
  },
  provider_not_configured: {
    presentation: 'provider_not_configured',
    message: 'ComicVine credentials are not configured on this server.',
    retryable: false,
  },
  provider_unavailable: {
    presentation: 'unavailable',
    message: 'ComicVine is unavailable right now. Your mapping is safe — try again.',
    retryable: true,
  },
  rate_limited: {
    presentation: 'rate_limited',
    message: 'ComicVine rate limited this request. Try again',
    retryable: true,
  },
  timeout: {
    presentation: 'timeout',
    message: 'ComicVine did not answer in time. Your mapping is safe — try again.',
    retryable: true,
  },
  invalid_response: {
    presentation: 'invalid_response',
    message: 'ComicVine returned an invalid response. Try again.',
    retryable: true,
  },
  persist_failed: {
    presentation: 'persist_failed',
    message: 'The refreshed details could not be saved on this server. Your mapping is safe — try again.',
    retryable: true,
  },
}

function messageWithDelay(base: string, retryAfterSeconds: number | null): string {
  if (retryAfterSeconds == null || retryAfterSeconds <= 0) return base
  const withoutPeriod = base.endsWith('.') ? base.slice(0, -1) : base
  return `${withoutPeriod} in ${retryAfterSeconds}s.`
}

export interface UseExactIssueCoverRefreshOptions {
  /** Canonical owned issue id. Null renders an idle, actionless state. */
  issueId: number | null
  /** Only a confirmed issue with a genuinely missing cover may refresh. */
  enabled: boolean
}

/**
 * One bounded, explicit repair action for an already-correctly-mapped issue
 * whose cover or details are missing (#6203).
 *
 * It calls the existing exact-issue `metadata:refresh` endpoint, re-reads the
 * shared card/intelligence projections on settle, and never removes the
 * confirmed identity, remaps, reads, rates or touches sibling mappings. There
 * is no timer, polling loop or per-card fanout: every attempt is a reader
 * click, and a provider delay only unlocks a later Retry.
 */
export function useExactIssueCoverRefresh({
  issueId,
  enabled,
}: UseExactIssueCoverRefreshOptions): ComicVineMetadataHydrationState {
  const [outcomeState, setOutcomeState] = useState<RefreshOutcome | null>(null)
  const [isRefreshing, setIsRefreshing] = useState(false)
  const [retryLocked, setRetryLocked] = useState(false)
  const issueIdRef = useRef(issueId)
  const enabledRef = useRef(enabled)
  const mountedRef = useRef(true)
  const inFlightRef = useRef(false)
  const nextRetryAtRef = useRef(0)
  const cooldownTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  issueIdRef.current = issueId
  enabledRef.current = enabled

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      if (cooldownTimerRef.current !== null) {
        clearTimeout(cooldownTimerRef.current)
        cooldownTimerRef.current = null
      }
    }
  }, [])

  // Navigating to another issue invalidates the previous issue's outcome.
  useEffect(() => {
    inFlightRef.current = false
    nextRetryAtRef.current = 0
    if (cooldownTimerRef.current !== null) {
      clearTimeout(cooldownTimerRef.current)
      cooldownTimerRef.current = null
    }
    setOutcomeState(null)
    setIsRefreshing(false)
    setRetryLocked(false)
  }, [issueId])

  const refresh = useCallback(async () => {
    const targetIssueId = issueIdRef.current
    if (targetIssueId == null || !enabledRef.current || inFlightRef.current) return

    if (Date.now() < nextRetryAtRef.current) {
      const waitSeconds = Math.ceil((nextRetryAtRef.current - Date.now()) / 1000)
      const details = OUTCOME_DETAILS.rate_limited
      setOutcomeState({
        details,
        message: messageWithDelay(details.message, waitSeconds),
        retryAfterSeconds: waitSeconds,
      })
      return
    }

    inFlightRef.current = true
    setIsRefreshing(true)
    try {
      const result = await comicVineApi.refreshMetadata(targetIssueId)
      if (!mountedRef.current || issueIdRef.current !== targetIssueId) return

      if (cooldownTimerRef.current !== null) {
        clearTimeout(cooldownTimerRef.current)
        cooldownTimerRef.current = null
      }
      const retryAfter = result.retry_after_seconds ?? null
      if (retryAfter != null && retryAfter > 0) {
        nextRetryAtRef.current = Date.now() + retryAfter * 1000
        setRetryLocked(true)
        cooldownTimerRef.current = setTimeout(() => {
          cooldownTimerRef.current = null
          if (!mountedRef.current) return
          setRetryLocked(false)
        }, retryAfter * 1000)
      } else {
        nextRetryAtRef.current = 0
        setRetryLocked(false)
      }

      const details = OUTCOME_DETAILS[result.outcome] ?? FAILED
      setOutcomeState({
        details,
        message: messageWithDelay(details.message, retryAfter),
        retryAfterSeconds: retryAfter,
      })
    } catch {
      if (!mountedRef.current || issueIdRef.current !== targetIssueId) return
      setOutcomeState({
        details: FAILED,
        message: FAILED.message,
        retryAfterSeconds: null,
      })
    } finally {
      if (issueIdRef.current === targetIssueId) {
        inFlightRef.current = false
        if (mountedRef.current) setIsRefreshing(false)
        // The refresh only persists provider metadata. Re-reading the shared
        // projections is what makes a newly available cover appear on the
        // originating card and after reload; it has no read/queue effects.
        void invalidateComicVineHydrationProjections(queryClient)
      }
    }
  }, [])

  return {
    presentation: outcomeState?.details.presentation ?? null,
    message: outcomeState?.message ?? null,
    isHydrating: isRefreshing,
    canRetry: outcomeState?.details.retryable ?? false,
    retryAfterSeconds: outcomeState?.retryAfterSeconds ?? null,
    retryLocked,
    retry: refresh,
  }
}
