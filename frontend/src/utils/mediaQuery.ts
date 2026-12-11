import { isFunction, isWindowDefined } from './runtimeChecks'

/** Whether `query` matches now; false where the browser has no media queries. */
export function matchesMediaQuery(query: string): boolean {
  return isWindowDefined() && isFunction(window.matchMedia) && window.matchMedia(query).matches
}

/**
 * Report `query` changes to `onChange` (with the current value first).
 * Returns the unsubscribe function; a no-op where media queries are missing.
 */
export function subscribeMediaQuery(query: string, onChange: (matches: boolean) => void): () => void {
  if (!isWindowDefined() || !isFunction(window.matchMedia)) return () => undefined
  const media = window.matchMedia(query)
  const update = () => onChange(media.matches)
  update()
  media.addEventListener('change', update)
  return () => media.removeEventListener('change', update)
}
