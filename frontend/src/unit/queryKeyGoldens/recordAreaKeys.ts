/**
 * Walks one `queryKeys` area and records every key that it builds (#7423).
 *
 * A static key and a zero-argument key are recorded as they are. A member
 * that takes arguments is recorded once per sample call from the area's
 * `<area>.samples.ts` file. The golden text marks `undefined` explicitly, so a
 * key that drops or adds an `undefined` slot still changes the golden file.
 */
import type { QueryKey } from '@tanstack/react-query'
import type { SampledKeys } from './defineKeySamples'

/** A `queryKeys` member: a static key or a function that builds one. */
export type KeyMember = QueryKey | ((...args: never[]) => QueryKey)

/** One `queryKeys` area, such as `queryKeys.queue`. */
export type KeyArea = Readonly<Record<string, KeyMember>>

type RecordedMember = QueryKey | { readonly samples: readonly QueryKey[] }

export interface RecordedAreaKeys {
  /** Golden text for the area, one entry per member in declaration order. */
  readonly golden: string
  /** Members that take arguments and have no sample calls. */
  readonly unsampled: readonly string[]
  /** Sample members that the area does not declare. */
  readonly unknownSamples: readonly string[]
}

const UNDEFINED_MARKER = '<undefined>'

function isStaticKey(member: KeyMember): member is QueryKey {
  return Array.isArray(member)
}

export function recordAreaKeys(area: KeyArea, sampled: SampledKeys | undefined): RecordedAreaKeys {
  const recorded = new Map<string, RecordedMember>()
  const unsampled: string[] = []
  for (const [member, value] of Object.entries(area)) {
    const samples = sampled?.get(member)
    if (samples !== undefined) {
      recorded.set(member, { samples })
    } else if (isStaticKey(value)) {
      recorded.set(member, value)
    } else if (value.length === 0) {
      recorded.set(member, value())
    } else {
      unsampled.push(member)
    }
  }
  const unknownSamples = [...(sampled?.keys() ?? [])].filter((member) => !recorded.has(member))
  const golden = JSON.stringify(
    Object.fromEntries(recorded),
    (_member, value) => (value === undefined ? UNDEFINED_MARKER : value),
    2,
  )
  return { golden: `${golden}\n`, unsampled, unknownSamples }
}
