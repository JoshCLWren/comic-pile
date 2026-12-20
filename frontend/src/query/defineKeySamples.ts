/**
 * Sample calls for the parameterized query keys of one area (#7423).
 *
 * Each `<area>.samples.ts` file beside the `*Keys.ts` modules names the calls that pin
 * the keys of one `queryKeys` area. The type requires one or more
 * sample calls for every member that takes arguments, so a new parameterized
 * key does not compile until it has a sample. `queryCacheContract.test.ts` walks
 * `queryKeys`, records every member, and compares the result with the
 * area's `<area>.keys.json` golden file.
 */
import type { QueryKey } from '@tanstack/react-query'

type ParameterizedMemberOf<Area, Member extends keyof Area> =
  Area[Member] extends (...args: infer Args) => QueryKey
    ? Args extends [] ? never : Member
    : never

/** Members of a key area that take one or more arguments, required or optional. */
export type ParameterizedMember<Area> = {
  [Member in keyof Area]-?: ParameterizedMemberOf<Area, Member>
}[keyof Area] & string

/** One sample call that builds a key from the area. */
export type KeySample<Area> = (keys: Area) => QueryKey

/**
 * One or more sample calls for every parameterized member of an area. The
 * tuple type rejects an empty list, so no member counts as sampled without a call.
 */
export type KeySamples<Area> = Record<
  ParameterizedMember<Area>,
  readonly [KeySample<Area>, ...KeySample<Area>[]]
>

/** The keys that the sample calls of one area produce, by member name. */
export type SampledKeys = ReadonlyMap<string, readonly QueryKey[]>

export function defineKeySamples<Area extends object>(area: Area, samples: KeySamples<Area>): SampledKeys {
  const sampled = new Map<string, readonly QueryKey[]>()
  const entries: [string, readonly KeySample<Area>[]][] = Object.entries(samples)
  for (const [member, calls] of entries) {
    sampled.set(member, calls.map((call) => call(area)))
  }
  return sampled
}
