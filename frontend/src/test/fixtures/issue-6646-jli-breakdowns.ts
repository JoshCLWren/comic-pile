/**
 * Issue #6646 deterministic fixture: the public "Justice League International /
 * Breakdowns" saved order — 69 issues across 11 publishing threads with 57
 * thread switches.
 *
 * Labels are real public bibliographic series names; every id is synthetic and
 * no private reading status is included. Test-only module: app code must never
 * import it, so the fixture is not hardcoded into the product.
 *
 * Array index is the authored position (1-based); each token is `series:issue`.
 */
import type { ReadingListReader as ReaderView } from '../../services/api-custom-cbl'

export const JLI_BREAKDOWNS_LEGEND = {
  A: 'Justice League America',
  E: 'Justice League Europe',
  IA: 'Justice League International / America Annuals',
  EA: 'Justice League Europe Annual (1990)',
  SO: 'Secret Origins',
  Q: 'Justice League Quarterly',
  GL: 'Green Lantern Vol. 3',
  IS: 'Justice League International Specials',
  MM: 'Martian Manhunter (1988)',
  J: 'JLA (1997)',
  MA: 'Martian Manhunter Annual (1998)',
} as const

type LegendKey = keyof typeof JLI_BREAKDOWNS_LEGEND

/** Synthetic but stable ComicPile publishing-thread ids, one per legend key. */
export const JLI_BREAKDOWNS_THREAD_IDS: Record<LegendKey, number> = {
  A: 9101,
  E: 9102,
  IA: 9103,
  EA: 9104,
  SO: 9105,
  Q: 9106,
  GL: 9107,
  IS: 9108,
  MM: 9109,
  J: 9110,
  MA: 9111,
}

export const JLI_BREAKDOWNS_SEQUENCE: readonly string[] = [
  // Positions 1–23
  'A:13', 'E:6', 'A:31', 'E:7', 'A:32', 'E:8', 'A:33', 'E:9', 'E:10', 'A:34', 'E:11', 'A:35',
  'A:36', 'E:12', 'A:37', 'A:38', 'A:39', 'A:40', 'E:13', 'E:14', 'A:41', 'A:42', 'IA:4',
  // Positions 24–46
  'EA:1', 'E:15', 'E:19', 'E:20', 'A:44', 'E:21', 'A:45', 'E:22', 'A:46', 'E:23', 'A:50', 'SO:33',
  'Q:1', 'E:28', 'A:51', 'E:29', 'Q:2', 'E:30', 'Q:3', 'A:52', 'Q:4', 'A:53', 'IA:5',
  // Positions 47–69
  'Q:5', 'EA:2', 'GL:18', 'E:31', 'A:54', 'E:32', 'A:55', 'E:33', 'A:56', 'E:34', 'IS:1', 'A:57',
  'IS:2', 'A:58', 'MM:1', 'MM:4', 'A:59', 'E:35', 'A:60', 'E:36', 'J:1', 'J:23', 'MA:1',
]

export const JLI_BREAKDOWNS_ISSUE_COUNT = JLI_BREAKDOWNS_SEQUENCE.length
export const JLI_BREAKDOWNS_THREAD_COUNT = new Set(
  JLI_BREAKDOWNS_SEQUENCE.map((token) => token.split(':')[0]),
).size
export const JLI_BREAKDOWNS_THREAD_SWITCHES = JLI_BREAKDOWNS_SEQUENCE.reduce(
  (count, token, index) =>
    index > 0 && token.split(':')[0] !== JLI_BREAKDOWNS_SEQUENCE[index - 1].split(':')[0]
      ? count + 1
      : count,
  0,
)

export const JLI_BREAKDOWNS_LIST_ID = 646
export const JLI_BREAKDOWNS_LIST_NAME = 'Justice League International / Breakdowns'

export type JliEntry = ReaderView['entries'][number]

function tokenParts(token: string) {
  const separator = token.indexOf(':')
  const rawKey = token.slice(0, separator)
  const issueNumber = token.slice(separator + 1)
  if (!Object.hasOwn(JLI_BREAKDOWNS_LEGEND, rawKey)) {
    throw new Error(`Unknown JLI fixture legend key: ${rawKey}`)
  }
  // SAFETY: the hasOwn guard above proves rawKey is one of the legend keys of JLI_BREAKDOWNS_LEGEND.
  return { key: rawKey as LegendKey, issueNumber }
}

/** Synthetic issue id for one authored position (1-based). */
export function jliIssueId(position: number): number {
  return 8000 + position
}

export function jliBreakdownsEntries(): JliEntry[] {
  return JLI_BREAKDOWNS_SEQUENCE.map((token, index) => {
    const position = index + 1
    const { key, issueNumber } = tokenParts(token)
    return {
      id: jliIssueId(position),
      position,
      issue_id: jliIssueId(position),
      thread_id: JLI_BREAKDOWNS_THREAD_IDS[key],
      series_name: JLI_BREAKDOWNS_LEGEND[key],
      issue_number: issueNumber,
      status: 'unread',
      gate: 'none',
      skipped: false,
      is_checkpoint: false,
      availability: 'available',
      checkpoint_target_issue_ids: [],
    }
  })
}

/**
 * Strict reader view for the fixture. Position 20 is blocked by the strict
 * earlier-unread rule on position 19, exactly as the v2 reader reports it; no
 * other gating is invented.
 */
export function jliBreakdownsReader(): ReaderView {
  const entries = jliBreakdownsEntries()
  const blocked = entries[19]
  const blocker = entries[18]
  return {
    list_id: JLI_BREAKDOWNS_LIST_ID,
    name: JLI_BREAKDOWNS_LIST_NAME,
    mode: 'strict',
    entries: entries.map((entry) =>
      entry.issue_id === blocked.issue_id
        ? {
            ...entry,
            availability: 'blocked',
            explanation: {
              is_blocked: true,
              blocking_reasons: [],
              blocking_dependencies: [
                {
                  issue_id: blocker.issue_id,
                  thread_id: blocker.thread_id,
                  thread_title: blocker.series_name,
                  issue_number: blocker.issue_number,
                  label: `Strict order in ${JLI_BREAKDOWNS_LIST_NAME}: waiting on ${blocker.series_name} #${blocker.issue_number}`,
                },
              ],
            },
          }
        : entry,
    ),
  }
}
