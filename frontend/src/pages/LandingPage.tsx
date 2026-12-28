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
      <section
        className="surface-panel grid items-center gap-6 rounded-2xl p-6 md:grid-cols-[minmax(0,1fr)_auto] md:p-8"
        aria-label="Cover-first hero"
      >
        <div className="space-y-4 text-center md:text-left">
          <p className="text-sm leading-relaxed text-[var(--theme-text-muted)]">
            Add your series, set how many issues remain, and roll. Comic Pile picks the next series
            from My Comics — respecting what you&apos;re actively reading, your reading order plans,
            and the series you&apos;ve rated highest. Choice paralysis solved; your stack stays
            yours.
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
              className="inline-flex h-11 items-center rounded-xl bg-[var(--theme-primary-action)] px-5 text-sm font-bold text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] focus:outline-none focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
            >
              Create your library
            </Link>
          </div>
          <p className="text-sm text-[var(--theme-text-muted)]">
            {isReturning ? 'Welcome back' : 'Already have an account?'}{' '}
            <Link
              to="/login"
              className="rounded-sm font-bold text-[var(--theme-primary-action)] underline-offset-4 transition-colors hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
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
        <ol className="mx-auto max-w-3xl list-decimal space-y-4 pl-6 text-sm leading-relaxed text-[var(--theme-text-muted)] marker:font-bold marker:text-[var(--theme-text-primary)]">
          <li className="space-y-1 pl-1">
            <p className="font-bold text-[var(--theme-text-primary)]">Build your library</p>
            <p>
              Add each series you want to read. Set how many issues remain and leave yourself
              notes. Every series keeps its own position, ratings, and progress.
            </p>
          </li>
          <li className="space-y-1 pl-1">
            <p className="font-bold text-[var(--theme-text-primary)]">Roll for your next read</p>
            <p>
              Hit Roll and the die draws from the top of My Comics — the die size is how many comics
              can be rolled, so a smaller die means fewer, more deliberate picks. Rating a series 4.0 or higher moves it
              to the front of My Comics and steps the die down; rating it lower slides it past the
              next roll and steps the die up. Ask for a light issue or a deep one and the draw is
              biased to match.
            </p>
          </li>
          <li className="space-y-1 pl-1">
            <p className="font-bold text-[var(--theme-text-primary)]">Read, rate, repeat</p>
            <p>
              The roll lands on a series with its reading progress and the next issue already loaded.
              Read it, then rate it 0.5–5.0. Your rating changes where the series sits tomorrow, and
              every session, rating, and reading order link stays stored — your place is never lost.
            </p>
          </li>
        </ol>
      </section>

      {/* What makes it different - concrete differentiators */}
      <section
        className="space-y-6 border-t border-[var(--theme-border)] pt-8"
        aria-labelledby="why-heading"
      >
        <h2 id="why-heading" className="text-xl font-bold text-[var(--theme-text-primary)] text-center">
          Why it&apos;s not just a tracker
        </h2>
        <dl className="grid gap-4 md:grid-cols-2 max-w-3xl mx-auto">
          <div className="space-y-1">
            <dt className="text-sm font-bold text-[var(--theme-text-primary)]">Weighted by your history</dt>
            <dd className="text-sm text-[var(--theme-text-muted)]">
              A series you rated 4.0 or higher climbs to the front of My Comics and shrinks your die,
              so the good stuff comes around more often. Rate it lower and it moves past the next
              roll. No popularity feed, no trending list — just what you already rated.
            </dd>
          </div>
          <div className="space-y-1">
            <dt className="text-sm font-bold text-[var(--theme-text-primary)]">Reading-order aware</dt>
            <dd className="text-sm text-[var(--theme-text-muted)]">
              Mark what to read first for an issue, or link a crossover event and its reading order.
              Until you have read what comes first, the series that needs it is held out of this
              roll entirely — story order beats the dice.
            </dd>
          </div>
          <div className="space-y-1">
            <dt className="text-sm font-bold text-[var(--theme-text-primary)]">Self-hosted by design</dt>
            <dd className="text-sm text-[var(--theme-text-muted)]">
              Self-hosted, MIT-licensed, PostgreSQL-backed. Your collection lives on your own
              hardware, with no cloud sync and no account on someone else&apos;s server.
            </dd>
          </div>
          <div className="space-y-1">
            <dt className="text-sm font-bold text-[var(--theme-text-primary)]">Built for the long stack</dt>
            <dd className="text-sm text-[var(--theme-text-muted)]">
              Big collections and multi-year runs are the normal case, not the demo case. Position in My Comics, issues remaining, per-issue progress, what to read first, and session history are
              all tracked for each series.
            </dd>
          </div>
        </dl>
      </section>

      <footer
        className="space-y-3 border-t border-[var(--theme-border)] pt-8 text-center"
        role="contentinfo"
      >
        <p className="mx-auto max-w-2xl text-sm leading-relaxed text-[var(--theme-text-muted)]">
          Comic Pile is a personal open-source project maintained by{' '}
          <a
            href="https://github.com/JoshCLWren"
            target="_blank"
            rel="noreferrer"
            className="rounded-sm font-bold text-[var(--theme-primary-action)] underline-offset-4 transition-colors hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            Josh
          </a>{' '}
          (JoshCLWren on GitHub). It turns a comic backlog into an actual reading habit: &quot;what
          should I read next?&quot; becomes a roll instead of another round of sorting the pile.
        </p>
        <p className="text-xs text-[var(--theme-text-muted)]">
          MIT-licensed ·{' '}
          <a
            href="https://github.com/JoshCLWren/comic-pile"
            target="_blank"
            rel="noreferrer"
            className="rounded-sm font-bold text-[var(--theme-primary-action)] underline-offset-4 transition-colors hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            Source on GitHub
          </a>
        </p>
      </footer>
    </PublicPageFrame>
  )
}
