/* readingGraph query keys (#6897): kept beside queryKeys.ts so readingGraph changes edit only this file. */

/**
 * Read-only prospective reading graph for a CBL adoption (#4020).
 *
 * The key includes the included source positions and the reader's series
 * answers, so each choice asks the server for the graph that answer produces
 * instead of re-deriving eligibility in the browser.
 */
export const readingGraphKeys = {
  all: ['readingGraph'] as const,
  status: () => ['readingGraph', 'status'] as const,
  preview: (
    sourceListId: number,
    includedPositions: number[],
    choices: Record<string, string>,
  ) => [
    'readingGraph',
    'preview',
    sourceListId,
    [...includedPositions].sort((left, right) => left - right),
    Object.entries(choices).sort(([left], [right]) => left.localeCompare(right)),
  ] as const,
}
