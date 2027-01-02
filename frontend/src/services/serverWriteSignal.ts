/**
 * Tells listeners that a request which can change server data has settled.
 *
 * It has no imports, so the API client can use it without a cycle. Used by the
 * library version freshness (#8410) to check the version after a local edit or
 * import instead of guessing which queries the write touched.
 */
type Listener = () => void

const listeners = new Set<Listener>()
const READ_METHODS: ReadonlySet<string> = new Set(['get', 'head', 'options'])

/** @returns Cleanup that removes the listener. */
export function onServerWriteSettled(listener: Listener): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/** Called by the API client for every settled request; reads and sign-in calls are ignored. */
export function noteSettledRequest(config?: { method?: string; url?: string }): void {
  const method = config?.method?.toLowerCase()
  if (!method || READ_METHODS.has(method) || config?.url?.startsWith('/v2/auth/')) return
  for (const listener of listeners) listener()
}