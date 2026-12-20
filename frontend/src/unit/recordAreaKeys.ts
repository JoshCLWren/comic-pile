/**
 * Walks one `queryKeys` area and records every key that it builds (#7423).
 *
 * A static key and a zero-argument key are recorded as they are. A member
 * that takes arguments is recorded once per sample call from the area's
 * `<area>.samples.ts` file. The golden text encodes every key losslessly, so
 * two different keys never give the same golden text (see `encodeKeyValue`).
 */
import type { QueryKey } from '@tanstack/react-query'
import type { SampledKeys } from '../query/defineKeySamples'
import { isBoolean, isNumber, isObject, isString, type JsonValue } from '../utils/runtimeChecks'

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

/**
 * Converts one key value into plain JSON with no loss.
 *
 * JSON has no `undefined`, `NaN` or `Infinity`, so each one becomes a tagged
 * object, for example `{ "$undefined": true }`. A real object key that starts
 * with `$` gets one more `$`. So a real object can never look like a tag, and
 * strings are never changed. Two different keys always give different text.
 * A value with no JSON form, such as a `Date` or a symbol, throws an error,
 * so the golden text never drops part of a key.
 */
export function encodeKeyValue(value: unknown): JsonValue {
  if (value === undefined) return { $undefined: true }
  if (value === null || isString(value) || isBoolean(value)) return value
  if (Number.isNaN(value) || value === Infinity || value === -Infinity) return { $number: String(value) }
  if (isNumber(value)) return value
  if (Array.isArray(value)) return value.map(encodeKeyValue)
  if (isObject(value)) {
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [key.startsWith('$') ? `$${key}` : key, encodeKeyValue(item)]),
    )
  }
  throw new Error(`A query key holds a value that has no JSON form: ${String(value)}`)
}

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
  const golden = JSON.stringify(encodeKeyValue(Object.fromEntries(recorded)), null, 2)
  return { golden: `${golden}\n`, unsampled, unknownSamples }
}
