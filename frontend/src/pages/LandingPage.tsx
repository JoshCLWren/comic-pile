import { useState } from 'react'
import { Link } from 'react-router-dom'
import { isReturningVisitor } from '../utils/returningVisitor'
import PublicPageFrame from '../components/public/PublicPageFrame'
import CoverStackHero from '../components/public/CoverStackHero'

export default function LandingPage() {
  const [isReturning] = useState<boolean>(() => isReturningVisitor())

  return (
    <PublicPageFrame
      eyebrow="Comic Pile · Roll to read. Rotate your stack."
      title="Let the dice pick your next read."
    >
      {/* Cover-led hero. The art is a decorative pile motif, not an owned library. */}
      <section className="surface-panel grid items-center gap-6 rounded-2xl p-6 md:grid-cols-[minmax(0,1fr)_auto] md:p-8" aria-label="Hero">
        <div className="space-y-4 text-center md:text-left">
          <p className="text-sm leading-relaxed text-[var(--theme-text-muted)]">
            Add your series, set how many issues remain, and roll. Comic Pile picks the next thread
            from your queue — respecting what you're actively reading, your continuity plans, and
            the series you've rated highest. Choice paralysis solved; your stack stays yours.
          </p>
          <div className="flex flex-wrap items-center justify-center gap-3 md:justify-start">
            <Link
              to="/demo"
              data-landing-try-demo
              className="action-quiet inline-flex h-11 items-center rounded-xl px-5 text-sm font-bold"
            >
              Try the live demo
            </Link>
            <Link
              to="/register"
              className="inline-flex h-11 items-center rounded-xl bg-[var(--theme-primary-action)] px-5 text-sm font-bold text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              Create your queue
            </Link>
          </div>
          {/* Returning-visitor sign-in prompt lives in the hero, not a second CTA panel. */}
          <p className="text-sm text-[var(--theme-text-muted)]">
            {isReturning ? 'Welcome back' : 'Already have an account?'}{' '}
            <Link
              to="/login"
              className="rounded font-bold text-[var(--theme-primary-action)] underline-offset-4 transition-colors hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              Sign in
            </Link>
          </p>
        </div>
        <CoverStackHero />
      </section>

      {/* How it works - explains the roll mechanic concretely */}
      <section className="space-y-6" aria-labelledby="how-heading">
        <h2 id="how-heading" className="text-xl font-bold text-[var(--theme-text-primary)] text-center">
          How the roll works
        </h2>
        <ol className="mx-auto max-w-2xl list-decimal space-y-4 pl-5 text-[var(--theme-text-muted)]">
          <li className="space-y-1">
            <h3 className="text-base font-bold text-[var(--theme-text-primary)]">Build your queue</h3>
            <p className="text-sm leading-relaxed">
              Add each series you want to read. Set how many issues remain and leave yourself
              notes. Every thread keeps its own position, ratings, and progress.
            </p>
          </li>
          <li className="space-y-1">
            <h3 className="text-base font-bold text-[var(--theme-text-primary)]">Roll for your next read</h3>
            <p className="text-sm leading-relaxed">
              Hit Roll and the die draws from the top of your queue — the die size is the pool,
              so a smaller die means fewer, more deliberate picks. Rating a series 4.0 or higher
              moves it to the front of the queue and steps the die down; rating it lower slides
              it past the next roll and steps the die up. Ask for a light issue or a deep one and
              the draw is biased to match.
            </p>
          </li>
          <li className="space-y-1">
            <h3 className="text-base font-bold text-[var(--theme-text-primary)]">Read, rate, repeat</h3>
            <p className="text-sm leading-relaxed">
              The roll lands on a thread with its reading progress and the next issue already
              loaded. Read it, then rate it 0.5–5.0. Your rating changes where the thread sits
              tomorrow, and every session, rating, and continuity link stays stored — your place
              is never lost.
            </p>
          </li>
        </ol>
      </section>

      {/* About / maintainer identity (issue #3071) — merged into the page footer. */}
      <footer className="space-y-3 border-t border-[var(--theme-border)] pt-6 text-center" role="contentinfo">
        <p className="mx-auto max-w-2xl text-sm leading-relaxed text-[var(--theme-text-muted)]">
          Comic Pile is a personal open-source project maintained by{' '}
          <a
            href="https://github.com/JoshCLWren"
            target="_blank"
            rel="noreferrer"
            className="rounded font-bold text-[var(--theme-primary-action)] underline-offset-4 transition-colors hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            Josh
          </a>{' '}
          MIT-licensed
        </p>
      </footer>
      <p className="text-xs text-[var(--theme-text-muted)]">
        MIT-licensed ·{' '}
        <a
          href="https://github.com/JoshCLWren/comic-pile"
          target="_blank"
          rel="noreferrer"
          className="rounded font-bold text-[var(--theme-primary-action)] underline-offset-4 transition-colors hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          Source on GitHub
        </a>
      </p>
    </PublicPageFrame>
  )
}