import { DICE_LADDER } from '../../components/diceLadder'
import { evaluateReadingProgress } from '../../utils/readingProgress'
import type { SessionThread } from '../../types'
import type { RatingThread, ThreadMetadata } from './types'

import { defaultLikedThreshold } from '../../utils/likedThreshold'

export function computePredictedDie(currentDie: number, rating: number | null, likedThreshold = defaultLikedThreshold): number {
  const die = currentDie || 6
  // No rating value at all (the manual surface can still be empty): the die
  // readout must not promise a move.
  if (rating === null) return die
  const idx = DICE_LADDER.indexOf(die)
  if (rating >= likedThreshold) {
    return idx > 0 ? DICE_LADDER[idx - 1] : DICE_LADDER[0]
  }
  return idx < DICE_LADDER.length - 1 ? DICE_LADDER[idx + 1] : DICE_LADDER[DICE_LADDER.length - 1]
}

export function mapSessionThreadToRatingThread(thread: SessionThread): RatingThread {
  return {
    id: thread.id,
    title: thread.title,
    issues_remaining: thread.issues_remaining ?? 0,
    queue_position: thread.queue_position ?? 0,
    total_issues: thread.total_issues ?? null,
    reading_progress: thread.reading_progress ?? null,
    issue_id: thread.issue_id ?? null,
    issue_number: thread.issue_number ?? null,
    issue_number_alias: thread.issue_number_alias ?? null,
    provider_issue_number: thread.provider_issue_number ?? null,
    next_issue_id: thread.next_issue_id ?? null,
    next_issue_number: thread.next_issue_number ?? null,
    last_rolled_result: thread.last_rolled_result ?? null,
    // A session thread carries no die for its recorded face: show no die rather
    // than the live one, which may already have moved (#7626).
    last_rolled_die_size: null,
  }
}

export function buildRatingThread(
  threadId: number | null,
  result: number | null,
  metadata: ThreadMetadata | null,
  sessionThread?: SessionThread | null
): RatingThread | null {
  if (metadata && metadata.title) {
    return {
      id: metadata.id ?? metadata.thread_id ?? Number(threadId),
      title: metadata.title,
      issues_remaining: metadata.issues_remaining ?? sessionThread?.issues_remaining ?? 0,
      queue_position: metadata.queue_position ?? sessionThread?.queue_position ?? 0,
      issue_id: metadata.issue_id ?? null,
      issue_number: metadata.issue_number ?? null,
      issue_number_alias: metadata.issue_number_alias ?? sessionThread?.issue_number_alias ?? null,
      provider_issue_number: metadata.provider_issue_number ?? sessionThread?.provider_issue_number ?? null,
      next_issue_id: metadata.next_issue_id ?? null,
      next_issue_number: metadata.next_issue_number ?? null,
      total_issues: metadata.total_issues ?? null,
      reading_progress: metadata.reading_progress ?? null,
      explanation: metadata.explanation ?? null,
      last_rolled_result: metadata.result ?? metadata.last_rolled_result ?? result ?? null,
      // Same object as the face: the offer names both, so a later die-state
      // read can never recompute one half of this line (#7626). A metadata
      // object that is already a rating thread keeps its stored pair.
      last_rolled_die_size: metadata.die_size ?? metadata.last_rolled_die_size ?? null,
    }
  }
  
  if (!threadId && sessionThread) {
    return mapSessionThreadToRatingThread(sessionThread)
  }
  
  if (sessionThread && sessionThread.id === Number(threadId)) {
    return mapSessionThreadToRatingThread(sessionThread)
  }
  
  return null
}

export function getRatingColorClass(rating: number | null, likedThreshold = defaultLikedThreshold): string {
  if (rating === null) return 'text-[var(--theme-text-muted)]'
  if (rating >= likedThreshold) return 'text-[var(--theme-personal-accent)]'
  if (rating < 2.0) return 'text-[var(--theme-danger)]'
  if (rating < 3.0) return 'text-[var(--theme-warning)]'
  return 'text-[var(--theme-comic-accent)]'
}

/**
 * Reading progress for the roll card, as a whole percentage.
 *
 * The counter invariant lives in `evaluateReadingProgress` so the roll card
 * and the thread page can never disagree about whether a series is readable.
 * Counters that violate the invariant report no progress instead of an
 * impossible negative percentage (#3595).
 */
export function getProgressPercentage(
  thread: { total_issues?: number | null; issues_remaining?: number | null } | null,
): number {
  const progress = evaluateReadingProgress(thread)
  return progress.status === 'known' ? progress.percentage : 0
}

export function createExplosion(): void {
  const layer = document.getElementById('explosion-layer')
  if (!layer) return
  const count = 50

  for (let i = 0; i < count; i++) {
    const p = document.createElement('div')
    p.className = 'particle'
    const angle = Math.random() * Math.PI * 2
    const dist = 150 + Math.random() * 250
    p.style.left = '50%'
    p.style.top = '50%'
    p.style.setProperty('--tx', Math.cos(angle) * dist + 'px')
    p.style.setProperty('--ty', Math.sin(angle) * dist + 'px')
    p.style.background = i % 2 ? 'var(--accent-red)' : 'var(--accent-amber)'
    layer.appendChild(p)
    setTimeout(() => p.remove(), 1000)
  }
}
