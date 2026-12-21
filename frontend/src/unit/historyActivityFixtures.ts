/**
 * Activity fixtures for the History timeline tests (#4822): the November 8,
 * 2026 production sequence (America/Chicago 09:42-10:01) the reader reported.
 */
import type { ActivityItem } from '../services/api-activity'

export function item(overrides: Partial<ActivityItem> & Pick<ActivityItem, 'event_id' | 'type' | 'timestamp'>): ActivityItem {
  return {
    die_before: null,
    die_after: null,
    rating: null,
    issue_id: null,
    thread_id: null,
    thread_title: null,
    issue_number: null,
    ...overrides,
  }
}

/**
 * The logical actions of the reported production sequence: the 09:46 snooze
 * precedes the roll it caused even though the roll's durable timestamp is
 * slightly earlier, and the two rating rows are one action. Listed oldest first
 * for readability; the resource serves the same stream newest first, and the
 * page must preserve whichever order it receives.
 */
export const PRODUCTION_SEQUENCE: ActivityItem[] = [
  item({
    event_id: 1050511,
    type: 'roll',
    timestamp: '2026-11-08T15:42:35.028000Z',
    die_before: 6,
    issue_id: 1121330,
    thread_id: 3153,
    thread_title: 'Saga',
    issue_number: '4',
  }),
  item({
    event_id: 1050512,
    type: 'snooze',
    timestamp: '2026-11-08T15:46:25.515000Z',
    die_before: 6,
    die_after: 8,
    thread_id: 3153,
    thread_title: 'Saga',
  }),
  item({
    event_id: 1050513,
    type: 'roll',
    timestamp: '2026-11-08T15:46:25.467000Z',
    die_before: 8,
    issue_id: 25301,
    thread_id: 3469,
    thread_title: 'Paper Girls',
    issue_number: '7',
  }),
  item({
    event_id: 1050514,
    type: 'snooze',
    timestamp: '2026-11-08T15:46:34.105000Z',
    die_before: 8,
    die_after: 10,
    thread_id: 3469,
    thread_title: 'Paper Girls',
  }),
  item({
    event_id: 1050515,
    type: 'roll',
    timestamp: '2026-11-08T15:46:34.066000Z',
    die_before: 10,
    issue_id: 52329,
    thread_id: 8417,
    thread_title: 'Astro City: Astra',
    issue_number: '2',
  }),
  item({
    event_id: 1050517,
    type: 'rate',
    timestamp: '2026-11-08T16:01:54.388000Z',
    die_before: 10,
    die_after: 8,
    rating: 4.5,
    issue_id: 52329,
    thread_id: 8417,
    thread_title: 'Astro City: Astra',
    issue_number: '2',
  }),
]
