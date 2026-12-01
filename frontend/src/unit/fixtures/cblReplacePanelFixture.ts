import type { ReplaceEntry } from '../../components/CblReplaceReviewPanel'

export const before: ReplaceEntry[] = [
  { comicId: 26360, title: 'Starman #55', included: true, saved: true, gate: 'none', skipped: false },
  { comicId: 30001, title: 'All-Star Comics #1', included: true, saved: true, gate: 'none', skipped: false },
]

export const after: ReplaceEntry[] = [
  {
    comicId: 26360,
    title: 'Starman #55',
    included: true,
    defaultIncluded: true,
    saved: true,
    gate: 'none',
    skipped: false,
    series_group_id: 'starman',
    series_name: 'Starman',
    volume_year: 1988,
    position: 0,
  },
  {
    comicId: 30002,
    title: 'JSA #1',
    included: true,
    defaultIncluded: true,
    saved: false,
    gate: 'none',
    skipped: false,
    series_group_id: 'jsa',
    series_name: 'JSA',
    volume_year: 1999,
    position: 1,
  },
  {
    comicId: 30001,
    title: 'All-Star Comics #1',
    included: true,
    manual: true,
    defaultIncluded: false,
    saved: true,
    gate: 'none',
    skipped: false,
    position: 2,
  },
]

