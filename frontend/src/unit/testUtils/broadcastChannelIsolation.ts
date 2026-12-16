// Vitest's vmThreads pool runs test files concurrently inside one Node process.
// Node's BroadcastChannel is process-wide, so a channel created in one test
// file's VM realm can deliver messages to another concurrently-running test
// file (for example `comic-pile-auth` logout broadcasts reaching an unrelated
// AuthProvider). Prefix each realm's channel names with a per-file token so
// channels only talk to channels created in the same test-file realm, while
// same-realm channels using the same logical name keep normal semantics.

type BroadcastChannelConstructor = typeof BroadcastChannel

export type BroadcastChannelScope = {
  BroadcastChannel?: unknown
  window?: unknown
}

const installedMarker = Symbol.for('comic-pile.tests.broadcastChannelIsolation')
let fallbackRealmSequence = 0

export function createRealmBroadcastChannelClass(
  NativeBroadcastChannel: BroadcastChannelConstructor,
  realmPrefix: string,
): BroadcastChannelConstructor {
  class RealmBroadcastChannel extends NativeBroadcastChannel {
    constructor(name: string) {
      super(`${realmPrefix}:${name}`)
    }
  }
  try {
    Object.defineProperty(RealmBroadcastChannel, 'name', {
      configurable: true,
      value: NativeBroadcastChannel.name,
    })
  } catch {
    // Some hosts make a constructor's name non-configurable; keep the class name.
  }
  return RealmBroadcastChannel
}

function createRealmPrefix(): string {
  const cryptoApi = globalThis.crypto as { randomUUID?: () => string } | undefined
  const randomUUID = cryptoApi?.randomUUID
  if (typeof randomUUID === 'function') {
    try {
      const uuid = randomUUID.call(cryptoApi)
      if (typeof uuid === 'string' && uuid.length > 0) return `realm-${uuid}`
    } catch {
      // Fall through to the non-crypto fallback below.
    }
  }
  fallbackRealmSequence += 1
  return `realm-${Date.now().toString(36)}-${fallbackRealmSequence.toString(36)}-${Math.random().toString(36).slice(2)}`
}

function asScope(value: unknown): BroadcastChannelScope | undefined {
  return typeof value === 'object' && value !== null ? (value as BroadcastChannelScope) : undefined
}

function isolatedDescriptor(
  original: PropertyDescriptor | undefined,
  isolated: BroadcastChannelConstructor,
): PropertyDescriptor {
  if (original && 'value' in original) return { ...original, value: isolated }
  return {
    configurable: original?.configurable ?? true,
    enumerable: original?.enumerable ?? false,
    writable: true,
    value: isolated,
  }
}

export function installBroadcastChannelIsolation(
  scope: BroadcastChannelScope = globalThis as unknown as BroadcastChannelScope,
): void {
  const targets: BroadcastChannelScope[] = [scope]
  const windowScope = asScope(scope.window)
  if (windowScope && windowScope !== scope) targets.push(windowScope)

  const pending = targets.filter(
    target =>
      Reflect.get(target, installedMarker) !== true &&
      typeof Reflect.get(target, 'BroadcastChannel') === 'function',
  )
  if (pending.length === 0) return

  const realmPrefix = `cp-test-${createRealmPrefix()}`
  const wrappers = new Map<BroadcastChannelConstructor, BroadcastChannelConstructor>()
  for (const target of pending) {
    const native = Reflect.get(target, 'BroadcastChannel') as BroadcastChannelConstructor
    let wrapper = wrappers.get(native)
    if (!wrapper) {
      wrapper = createRealmBroadcastChannelClass(native, realmPrefix)
      wrappers.set(native, wrapper)
    }
    Object.defineProperty(
      target,
      'BroadcastChannel',
      isolatedDescriptor(Object.getOwnPropertyDescriptor(target, 'BroadcastChannel'), wrapper),
    )
    Object.defineProperty(target, installedMarker, {
      configurable: true,
      value: true,
    })
  }
}
