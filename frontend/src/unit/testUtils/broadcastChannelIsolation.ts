// Vitest's vmThreads pool runs test files concurrently inside one Node process.
// Node's BroadcastChannel is process-wide, so a channel created in one test
// file's VM realm can deliver messages to another concurrently-running test
// file (for example `comic-pile-auth` logout broadcasts reaching an unrelated
// AuthProvider). Prefix each realm's channel names with a per-file token so
// channels only talk to channels created in the same test-file realm, while
// same-realm channels using the same logical name keep normal semantics.

type BroadcastChannelConstructor = typeof BroadcastChannel

export type BroadcastChannelScope = {
  BroadcastChannel?: BroadcastChannelConstructor
  window?: BroadcastChannelScope
}

const isolatedScopes = new WeakSet<BroadcastChannelScope>()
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
  try {
    const uuid = globalThis.crypto?.randomUUID?.()
    if (uuid) return `realm-${uuid}`
  } catch {
    // Fall through to the non-crypto fallback below.
  }
  fallbackRealmSequence += 1
  return `realm-${Date.now().toString(36)}-${fallbackRealmSequence.toString(36)}-${Math.random().toString(36).slice(2)}`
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
  scope: BroadcastChannelScope = globalThis,
): void {
  const targets: BroadcastChannelScope[] = [scope]
  if (scope.window && scope.window !== scope) targets.push(scope.window)

  const pending = targets.filter(
    target => !isolatedScopes.has(target) && target.BroadcastChannel !== undefined,
  )
  if (pending.length === 0) return

  const realmPrefix = `cp-test-${createRealmPrefix()}`
  const wrappers = new Map<BroadcastChannelConstructor, BroadcastChannelConstructor>()
  for (const target of pending) {
    const native = target.BroadcastChannel
    if (native === undefined) continue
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
    isolatedScopes.add(target)
  }
}
