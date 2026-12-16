// Vitest's vmThreads pool runs test files concurrently inside one Node process.
// Node's BroadcastChannel is process-wide, so a channel created in one test
// file's VM realm can deliver messages to another concurrently-running test
// file (for example `comic-pile-auth` logout broadcasts reaching an unrelated
// AuthProvider). Prefix each realm's channel names with a per-file token so
// channels only talk to channels created in the same test-file realm, while
// same-realm channels using the same logical name keep normal semantics.

type BroadcastChannelConstructor = typeof BroadcastChannel

const installedMarker = Symbol.for('comic-pile.tests.broadcastChannelIsolation')

export function createRealmBroadcastChannelClass(
  NativeBroadcastChannel: BroadcastChannelConstructor,
  realmPrefix: string,
): BroadcastChannelConstructor {
  class RealmBroadcastChannel extends NativeBroadcastChannel {
    constructor(name: string) {
      super(`${realmPrefix}:${name}`)
    }
  }
  return RealmBroadcastChannel
}

function createRealmPrefix(): string {
  const cryptoApi = globalThis.crypto as { randomUUID?: () => string } | undefined
  if (cryptoApi && typeof cryptoApi.randomUUID === 'function') {
    return `realm-${cryptoApi.randomUUID()}`
  }
  return `realm-${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`
}

export function installBroadcastChannelIsolation(): void {
  const NativeBroadcastChannel = globalThis.BroadcastChannel
  if (typeof NativeBroadcastChannel !== 'function') return
  if (Reflect.get(globalThis, installedMarker) === true) return

  const IsolatedBroadcastChannel = createRealmBroadcastChannelClass(
    NativeBroadcastChannel,
    `cp-test-${createRealmPrefix()}`,
  )
  Object.defineProperty(globalThis, 'BroadcastChannel', {
    configurable: true,
    writable: true,
    value: IsolatedBroadcastChannel,
  })
  Object.defineProperty(globalThis, installedMarker, {
    configurable: true,
    value: true,
  })
}
