import { useState, type CSSProperties } from 'react'
import { Link } from 'react-router-dom'
import { CubeIcon, UserIcon } from '@heroicons/react/24/outline'
import { useQuery } from '@tanstack/react-query'
import { demoApi, type DemoApi } from '../services/api-demo'
import { queryKeys } from '../query/queryKeys'
import CoverStackHero from '../components/public/CoverStackHero'

const RATING_MIN = 0.5
const RATING_MAX = 5
const RATING_STEP = 0.5
const DEFAULT_RATING = 4

// Mirrors the die ladder the landing page describes: a 4.0 or higher rating
// promotes a series, anything lower defers it.
const QUEUE_PROMOTION_THRESHOLD = 4

interface DemoRollPageProps {
  /** Injectable demo service seam so tests can supply a controllable transport. */
  api?: DemoApi
}

export default function DemoRollPage({ api = demoApi }: DemoRollPageProps) {
  const [rating, setRating] = useState(DEFAULT_RATING)
  const [rated, setRated] = useState(false)

  const { data, isPending, isError, refetch } = useQuery({
    queryKey: queryKeys.demo.roll(),
    queryFn: () => api.roll(),
  })

  const ratingFillPct = ((rating - RATING_MIN) / (RATING_MAX - RATING_MIN)) * 100

  if (isPending) {
    return (
      <div className="min-h-screen flex items-center justify-center px-4 py-12 bg-[var(--theme-bg-page)]" data-testid="demo-roll-loading">
        <div className="text-center space-y-3">
          <CubeIcon className="h-10 w-10 mx-auto animate-spin text-[var(--theme-comic-accent)]" aria-hidden="true" />
          <p className="text-sm font-bold text-[var(--theme-text-muted)]">Seeding sample roll…</p>
        </div>
      </div>
    )
  }

  if (isError || !data) {
    return (
      <div className="min-h-screen flex items-center justify-center px-4 py-12 bg-[var(--theme-bg-page)]" data-testid="demo-roll-error">
        <div className="surface-panel mx-auto max-w-md space-y-4 rounded-2xl p-6 text-center">
          <h1 className="text-xl font-black tracking-tight text-[var(--theme-text-primary)]">
            The sample roll didn't load
          </h1>
          <p className="text-sm text-[var(--theme-text-muted)]">
            Nothing was saved. Try again, or head back to the landing page.
          </p>
          <div className="flex flex-wrap items-center justify-center gap-3">
            <button
              type="button"
              onClick={() => refetch()}
              className="inline-flex h-12 items-center gap-2 rounded-xl bg-[var(--theme-primary-action)] px-6 text-sm font-black text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] focus:outline-none focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
              data-testid="demo-retry"
            >
              Try again
            </button>
            <Link
              to="/"
              className="action-quiet inline-flex h-12 items-center rounded-xl px-6 text-sm font-bold"
            >
              Back to Comic Pile
            </Link>
          </div>
        </div>
      </div>
    )
  }

  return (
    <div className="min-h-screen bg-[var(--theme-bg-page)] px-4 py-12" data-testid="demo-roll-page">
      <div className="mx-auto max-w-2xl space-y-6">
        <section
          aria-label="Guest demo"
          className="surface-panel grid items-center gap-4 rounded-2xl p-5 md:grid-cols-[minmax(0,1fr)_auto]"
        >
          <div className="space-y-2 text-center md:text-left">
            <h1 className="text-xl font-black tracking-tight text-[var(--theme-text-primary)]">
              Roll once. Then build your stack.
            </h1>
            <p className="text-sm text-[var(--theme-text-muted)]">
              A read-only look at the roll flow: no account, no library, nothing saved.
            </p>
          </div>
          <CoverStackHero />
        </section>

        <section
          aria-label="Roll result"
          aria-describedby="demo-sample-status"
          className="surface-panel space-y-5 rounded-2xl p-6"
        >
          <div className="space-y-1">
            <p id="demo-sample-status" className="text-xs font-bold text-[var(--theme-warning)]">
              Sample data — nothing is saved.
            </p>
            <h2 className="text-xl font-black tracking-tight text-[var(--theme-text-primary)]">{data.title}</h2>
          </div>

          <dl className="grid grid-cols-2 gap-3 text-sm sm:grid-cols-3">
            <div>
              <dt className="text-xs text-[var(--theme-text-muted)]">Issues remaining</dt>
              <dd className="font-bold text-[var(--theme-text-primary)]">{data.issues_remaining}</dd>
            </div>
            <div>
              <dt className="text-xs text-[var(--theme-text-muted)]">Die / result</dt>
              <dd className="font-bold text-[var(--theme-text-primary)]">d{data.die_size} → {data.result}</dd>
            </div>
            <div>
              <dt className="text-xs text-[var(--theme-text-muted)]">Reading progress</dt>
              <dd className="font-bold text-[var(--theme-text-primary)]">{data.reading_progress ?? '—'}</dd>
            </div>
          </dl>

          <p className="text-sm text-[var(--theme-text-muted)]">{data.explanation}</p>

          <div className="space-y-4 border-t border-[var(--theme-border)] pt-5">
            <div className="flex items-baseline justify-between gap-3">
              <h3 className="text-base font-bold text-[var(--theme-text-primary)]">Rate the sample read</h3>
              <p
                id="demo-rating-value"
                className="text-3xl font-black text-[var(--theme-personal-accent)]"
                data-testid="demo-rating-value"
              >
                {rating.toFixed(1)}
              </p>
            </div>

            <input
              type="range"
              name="demo-rating"
              min={RATING_MIN}
              max={RATING_MAX}
              step={RATING_STEP}
              value={rating}
              className="rating-slider h-4 w-full"
              // SAFETY: the custom property is read by the slider fill gradient, not by React's CSSProperties
              style={{ '--slider-fill': `${ratingFillPct}%` } as CSSProperties}
              aria-label="Sample rating from 0.5 to 5.0 in steps of 0.5"
              aria-describedby="demo-rating-effect"
              data-testid="demo-rating-input"
              onChange={(event) => {
                setRating(Number(event.target.value))
                setRated(true)
              }}
            />

            <p id="demo-rating-effect" className="text-xs text-[var(--theme-text-muted)]">
              {rating >= QUEUE_PROMOTION_THRESHOLD
                ? 'In a real library this rating moves the series to the front of your queue and steps your die down.'
                : 'In a real library this rating slides the series past the next roll and steps your die up.'}
            </p>

            <p aria-live="polite" className="text-sm text-[var(--theme-text-muted)]">
              {rated ? (
                <span className="font-bold text-[var(--theme-comic-accent)]" data-testid="demo-rated">
                  {`Rated ${rating.toFixed(1)} — held in this demo session only, never saved.`}
                </span>
              ) : (
                'Move the slider to see how a rating changes tomorrow’s roll.'
              )}
            </p>
          </div>
        </section>

        <div className="flex flex-wrap items-center justify-center gap-3">
          <Link
            to="/register"
            className="inline-flex h-12 items-center gap-2 rounded-xl bg-[var(--theme-primary-action)] px-6 text-sm font-black text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] focus:outline-none focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
            data-testid="demo-signup-cta"
          >
            <UserIcon className="h-4 w-4" aria-hidden="true" /> Create your queue
          </Link>
          <Link
            to="/login"
            className="action-quiet inline-flex h-12 items-center rounded-xl px-6 text-sm font-bold"
            data-testid="demo-login-cta"
          >
            Sign in
          </Link>
        </div>

        <div className="text-center">
          <Link
            to="/"
            className="text-sm font-bold text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-text-primary)]"
          >
            ← Back to Comic Pile
          </Link>
        </div>
      </div>
    </div>
  )
}
