import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react'
import { queryClient } from '../query/queryClient'
import { invalidateAfterResumeRecovery } from '../query/cacheEffects'
import { isDefinitiveAuthenticationFailure } from '../services/authFailure'

const RESUME_REQUEST_TIMEOUT_MS = 15000
const RESUME_RETRY_DELAY_MS = 750
const MAX_RESUME_ATTEMPTS = 2
const AUTOMATIC_MIN_BACKGROUND_INTERVAL_MS = 60000

type RecoveryState = 'idle' | 'reconnecting' | 'failed'
type RecoveryMode = 'automatic' | 'explicit'

interface ResumeRecoveryProps {
  children: ReactNode
  revalidateSession: (timeout: number) => Promise<void>
  recoverSession: (timeout: number) => Promise<void>
}

function delay(milliseconds: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, milliseconds))
}

export default function ResumeRecovery({
  children,
  revalidateSession,
  recoverSession,
}: ResumeRecoveryProps) {
  const [recoveryState, setRecoveryState] = useState<RecoveryState>('idle')
  const requestSequence = useRef(0)
  const lastSuccessfulValidationAt = useRef(0)
  const explicitRecoveryActive = useRef(false)
  const automaticRecoveryInFlight = useRef(false)
  const hiddenAt = useRef<number | null>(null)
  const lastTriggerWasBfcache = useRef(false)

  const runRecovery = useCallback(async (mode: RecoveryMode, options?: { bypassGate?: boolean }) => {
    if (mode === 'automatic') {
      if (explicitRecoveryActive.current) {
        hiddenAt.current = null
        return
      }
      if (automaticRecoveryInFlight.current) {
        hiddenAt.current = null
        return
      }

      const bypassGate = options?.bypassGate === true
      const now = Date.now()
      const hiddenStartedAt = hiddenAt.current
      hiddenAt.current = null

      if (!bypassGate) {
        const hiddenIsBrief =
          hiddenStartedAt !== null &&
          now - hiddenStartedAt < AUTOMATIC_MIN_BACKGROUND_INTERVAL_MS
        const lastSuccessIsRecent =
          lastSuccessfulValidationAt.current > 0 &&
          now - lastSuccessfulValidationAt.current < AUTOMATIC_MIN_BACKGROUND_INTERVAL_MS

        if (hiddenStartedAt !== null) {
          if (hiddenIsBrief || lastSuccessIsRecent) {
            return
          }
        } else if (lastSuccessIsRecent) {
          return
        }
      }

      automaticRecoveryInFlight.current = true
    } else {
      explicitRecoveryActive.current = true
    }

    const sequence = ++requestSequence.current
    if (mode === 'explicit') {
      setRecoveryState('reconnecting')
    }
    const recover = mode === 'explicit' ? recoverSession : revalidateSession

    try {
      for (let attempt = 1; attempt <= MAX_RESUME_ATTEMPTS; attempt += 1) {
        try {
          await recover(RESUME_REQUEST_TIMEOUT_MS)
          if (sequence !== requestSequence.current) {
            return
          }
          // Data/auth recovery only (#2582): refresh the scoped resume set.
          // ResumeRecovery never restores or repositions the viewport — that
          // is owned exclusively by the route restoration layer.
          await invalidateAfterResumeRecovery(queryClient)
          if (sequence !== requestSequence.current) {
            return
          }
          if (mode === 'automatic') {
            lastSuccessfulValidationAt.current = Date.now()
            hiddenAt.current = null
            lastTriggerWasBfcache.current = false
          }
          setRecoveryState('idle')
          return
        } catch (error) {
          if (isDefinitiveAuthenticationFailure(error)) {
            if (mode === 'automatic') {
              lastSuccessfulValidationAt.current = Date.now()
              hiddenAt.current = null
              lastTriggerWasBfcache.current = false
            }
            return
          }
          if (attempt < MAX_RESUME_ATTEMPTS) {
            await delay(RESUME_RETRY_DELAY_MS)
          }
        }
      }

      if (sequence === requestSequence.current) {
        setRecoveryState('failed')
      }
    } finally {
      if (mode === 'automatic') {
        automaticRecoveryInFlight.current = false
      }
      if (mode === 'explicit' && sequence === requestSequence.current) {
        explicitRecoveryActive.current = false
      }
    }
  }, [recoverSession, revalidateSession])

  useEffect(() => {
    if (document.visibilityState === 'hidden') {
      if (hiddenAt.current === null) {
        hiddenAt.current = Date.now()
      }
    }

    const handlePageShow = (event: PageTransitionEvent) => {
      if (event.persisted) {
        lastTriggerWasBfcache.current = true
        hiddenAt.current = null
        void runRecovery('automatic', { bypassGate: true })
      }
    }
    const handleVisibilityChange = () => {
      if (document.visibilityState === 'hidden') {
        if (hiddenAt.current === null) {
          hiddenAt.current = Date.now()
        }
        return
      }
      if (document.visibilityState === 'visible') {
        if (lastTriggerWasBfcache.current) {
          lastTriggerWasBfcache.current = false
          void runRecovery('automatic', { bypassGate: true })
          return
        }
        void runRecovery('automatic')
      }
    }

    window.addEventListener('pageshow', handlePageShow)
    document.addEventListener('visibilitychange', handleVisibilityChange)
    return () => {
      requestSequence.current += 1
      explicitRecoveryActive.current = false
      automaticRecoveryInFlight.current = false
      hiddenAt.current = null
      lastTriggerWasBfcache.current = false
      window.removeEventListener('pageshow', handlePageShow)
      document.removeEventListener('visibilitychange', handleVisibilityChange)
    }
  }, [runRecovery])

  return (
    <>
      {children}
      {recoveryState !== 'idle' && (
        <div
          aria-live="assertive"
          className="fixed inset-x-3 top-3 z-[100] mx-auto max-w-md rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4 shadow-lg"
          role={recoveryState === 'failed' ? 'alert' : 'status'}
        >
          {recoveryState === 'reconnecting' ? (
            <p className="text-sm font-medium text-[var(--theme-text-muted)]">Reconnecting ComicPile...</p>
          ) : (
            <>
              <p className="font-semibold text-[var(--theme-text-primary)]">ComicPile could not reconnect</p>
              <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
                Your last screen is still here. Retry the connection or reload the app.
              </p>
              <div className="mt-3 flex gap-2">
                <button
                  className="rounded-lg bg-[var(--theme-bg-page)] px-3 py-2 text-sm font-medium text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                  onClick={() => void runRecovery('explicit')}
                  type="button"
                >
                  Retry
                </button>
                <button
                  className="rounded-lg border border-[var(--theme-border)] px-3 py-2 text-sm font-medium text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                  onClick={() => window.location.reload()}
                  type="button"
                >
                  Reload
                </button>
              </div>
            </>
          )}
        </div>
      )}
    </>
  )
}
