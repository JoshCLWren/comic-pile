/** Reader-facing names for the activity types the native resource can emit. */
import type { components } from '../generated/openapi'

/** Reader-visible activity type wire values published by the native resource. */
export type ActivityType = components['schemas']['ActivityTypeFilter']

/** Reader-facing name for a logical action the activity resource emits. */
export function activityLabel(type: string): string {
  switch (type) {
    case 'roll':
      return 'Rolled'
    case 'snooze':
      return 'Snoozed'
    case 'unsnooze':
      return 'Unsnoozed'
    case 'rate':
      return 'Rated'
    case 'manual_die':
      return 'Set die'
    case 'reset_dice':
      return 'Reset die'
    case 'dismiss':
      return 'Dismissed the roll'
    case 'undo':
      return 'Restored'
    case 'rolled_but_skipped':
      return 'Skipped'
    case 'issue_read':
      return 'Marked read'
    case 'issue_command':
      return 'Logged issue action'
    case 'issue_unread':
      return 'Marked unread'
    default:
      return type.replaceAll('_', ' ').replace(/^./, (letter) => letter.toUpperCase())
  }
}

/**
 * Types selectable in the History activity-type filter.
 *
 * `satisfies` ties every option to the generated contract union, so adding or
 * renaming a server type can no longer leave this list silently out of sync.
 */
export const ACTIVITY_TYPE_OPTIONS = [
  'roll',
  'snooze',
  'unsnooze',
  'rate',
  'manual_die',
  'reset_dice',
  'dismiss',
  'undo',
  'rolled_but_skipped',
  'issue_read',
  'issue_command',
  'issue_unread',
] as const satisfies readonly ActivityType[]

/** Narrow a free-form filter string to a published reader-visible type. */
export function isActivityType(value: string): value is ActivityType {
  return (ACTIVITY_TYPE_OPTIONS as readonly string[]).includes(value)
}
