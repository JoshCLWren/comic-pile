import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  createRealmBroadcastChannelClass,
  installBroadcastChannelIsolation,
  type BroadcastChannelScope,
} from './testUtils/broadcastChannelIsolation'

const openChannels: BroadcastChannel[] = []

function track(channel: BroadcastChannel): BroadcastChannel {
  openChannels.push(channel)
  return channel
}

function receiveNext(channel: BroadcastChannel): Promise<unknown> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      channel.removeEventListener('message', onMessage)
      reject(new Error('Timed out waiting for BroadcastChannel message'))
    }, 2000)
    function onMessage(event: Event): void {
      clearTimeout(timer)
      resolve((event as MessageEvent).data)
    }
    channel.addEventListener('message', onMessage, { once: true })
  })
}

async function flushBroadcastDeliveries(): Promise<void> {
  await new Promise<void>(resolve => setTimeout(resolve, 0))
}

afterEach(() => {
  for (const channel of openChannels.splice(0)) channel.close()
  vi.unstubAllGlobals()
})

describe('BroadcastChannel realm isolation', () => {
  it('keeps same-name channels in different realms from cross-talking while same-realm channels still deliver', async () => {
    const RealmA = createRealmBroadcastChannelClass(globalThis.BroadcastChannel, 'realm-a')
    const RealmB = createRealmBroadcastChannelClass(globalThis.BroadcastChannel, 'realm-b')

    const aSender = track(new RealmA('comic-pile-auth'))
    const aReceiver = track(new RealmA('comic-pile-auth'))
    const bSender = track(new RealmB('comic-pile-auth'))
    const bReceiver = track(new RealmB('comic-pile-auth'))

    const aReceived: unknown[] = []
    const bReceived: unknown[] = []
    aReceiver.addEventListener('message', event => {
      aReceived.push((event as MessageEvent).data)
    })
    bReceiver.addEventListener('message', event => {
      bReceived.push((event as MessageEvent).data)
    })

    const aDelivery = receiveNext(aReceiver)
    const bDelivery = receiveNext(bReceiver)
    bSender.postMessage({ type: 'logout', realm: 'b' })
    aSender.postMessage({ type: 'logout', realm: 'a' })

    await expect(bDelivery).resolves.toEqual({ type: 'logout', realm: 'b' })
    await expect(aDelivery).resolves.toEqual({ type: 'logout', realm: 'a' })
    await flushBroadcastDeliveries()

    expect(aReceived).toEqual([{ type: 'logout', realm: 'a' }])
    expect(bReceived).toEqual([{ type: 'logout', realm: 'b' }])
  })

  it('preserves the native constructor name', () => {
    const Native = globalThis.BroadcastChannel
    const Realm = createRealmBroadcastChannelClass(Native, 'realm-name')
    expect(Realm.name).toBe(Native.name)
  })

  it('installs an isolated constructor on globalThis and window in test setup', () => {
    const installed = globalThis.BroadcastChannel
    expect(typeof installed).toBe('function')
    const globalChannel = track(new installed('comic-pile-auth'))
    expect(globalChannel.name).toMatch(/^cp-test-realm-.+:comic-pile-auth$/)

    if (typeof window !== 'undefined' && typeof window.BroadcastChannel === 'function') {
      const windowChannel = track(new window.BroadcastChannel('comic-pile-auth'))
      expect(windowChannel.name).toBe(globalChannel.name)
    }
  })

  it('patches a separate window alias to the same isolated constructor', () => {
    const base = globalThis.BroadcastChannel
    const windowScope: BroadcastChannelScope = { BroadcastChannel: base }
    const scope: BroadcastChannelScope = { BroadcastChannel: base, window: windowScope }
    installBroadcastChannelIsolation(scope)

    expect(scope.BroadcastChannel).not.toBe(base)
    expect(windowScope.BroadcastChannel).toBe(scope.BroadcastChannel)
  })

  it('is idempotent when installed more than once', () => {
    const scope: BroadcastChannelScope = { BroadcastChannel: globalThis.BroadcastChannel }
    installBroadcastChannelIsolation(scope)
    const installed = scope.BroadcastChannel
    expect(typeof installed).toBe('function')

    installBroadcastChannelIsolation(scope)
    expect(scope.BroadcastChannel).toBe(installed)
  })

  it('does nothing when no BroadcastChannel constructor exists', () => {
    const windowScope: BroadcastChannelScope = {}
    const scope: BroadcastChannelScope = { BroadcastChannel: undefined, window: windowScope }
    installBroadcastChannelIsolation(scope)

    expect(scope.BroadcastChannel).toBeUndefined()
    expect(windowScope.BroadcastChannel).toBeUndefined()
    expect('BroadcastChannel' in windowScope).toBe(false)
  })

  it('preserves the original BroadcastChannel property descriptor', () => {
    const base = globalThis.BroadcastChannel
    const scope: BroadcastChannelScope = {}
    Object.defineProperty(scope, 'BroadcastChannel', {
      configurable: true,
      enumerable: true,
      value: base,
      writable: true,
    })
    installBroadcastChannelIsolation(scope)

    const descriptor = Object.getOwnPropertyDescriptor(scope, 'BroadcastChannel')
    expect(descriptor?.enumerable).toBe(true)
    expect(descriptor?.configurable).toBe(true)
    expect(descriptor?.writable).toBe(true)
    expect(descriptor?.value).not.toBe(base)
  })

  it('assigns distinct prefixes to separately installed realms', () => {
    const base = globalThis.BroadcastChannel
    const scopeA: BroadcastChannelScope = { BroadcastChannel: base }
    const scopeB: BroadcastChannelScope = { BroadcastChannel: base }
    installBroadcastChannelIsolation(scopeA)
    installBroadcastChannelIsolation(scopeB)

    const ChannelA = scopeA.BroadcastChannel as typeof BroadcastChannel
    const ChannelB = scopeB.BroadcastChannel as typeof BroadcastChannel
    const channelA = track(new ChannelA('comic-pile-auth'))
    const channelB = track(new ChannelB('comic-pile-auth'))

    expect(channelA.name).toMatch(/^cp-test-realm-.+:comic-pile-auth$/)
    expect(channelB.name).toMatch(/^cp-test-realm-.+:comic-pile-auth$/)
    expect(channelA.name).not.toBe(channelB.name)
  })

  it('restores the isolated constructor after explicit global stubbing', async () => {
    const installed = globalThis.BroadcastChannel
    expect(typeof installed).toBe('function')

    vi.stubGlobal('BroadcastChannel', undefined)
    expect(globalThis.BroadcastChannel).toBeUndefined()
    vi.unstubAllGlobals()
    expect(globalThis.BroadcastChannel).toBe(installed)

    class CustomBroadcastChannel {
      close(): void {}
      postMessage(): void {}
    }
    vi.stubGlobal('BroadcastChannel', CustomBroadcastChannel)
    expect(globalThis.BroadcastChannel).toBe(CustomBroadcastChannel)
    vi.unstubAllGlobals()
    expect(globalThis.BroadcastChannel).toBe(installed)

    const sender = track(new installed('comic-pile-auth'))
    const receiver = track(new installed('comic-pile-auth'))
    const delivery = receiveNext(receiver)
    sender.postMessage({ type: 'logout' })
    await expect(delivery).resolves.toEqual({ type: 'logout' })
  })
})
