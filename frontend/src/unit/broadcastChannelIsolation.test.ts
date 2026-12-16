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

function receiveNext(channel: BroadcastChannel): Promise<string> {
  return new Promise(resolve => {
    channel.addEventListener('message', event => resolve(event.data), { once: true })
  })
}

async function flushBroadcastDeliveries(): Promise<void> {
  await Promise.resolve()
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

    const aReceived: string[] = []
    const bReceived: string[] = []
    aReceiver.addEventListener('message', event => {
      aReceived.push(event.data)
    })
    bReceiver.addEventListener('message', event => {
      bReceived.push(event.data)
    })

    const aDelivery = receiveNext(aReceiver)
    const bDelivery = receiveNext(bReceiver)
    bSender.postMessage('logout-b')
    aSender.postMessage('logout-a')

    await expect(bDelivery).resolves.toBe('logout-b')
    await expect(aDelivery).resolves.toBe('logout-a')
    await flushBroadcastDeliveries()

    expect(aReceived).toEqual(['logout-a'])
    expect(bReceived).toEqual(['logout-b'])
  })

  it('preserves the native constructor name', () => {
    const Native = globalThis.BroadcastChannel
    const Realm = createRealmBroadcastChannelClass(Native, 'realm-name')
    expect(Realm.name).toBe(Native.name)
  })

  it('installs an isolated constructor on globalThis and window in test setup', () => {
    const installed = globalThis.BroadcastChannel
    expect(installed).toBeTypeOf('function')
    const globalChannel = track(new installed('comic-pile-auth'))
    expect(globalChannel.name).toMatch(/^cp-test-realm-.+:comic-pile-auth$/)

    const windowChannel = track(new window.BroadcastChannel('comic-pile-auth'))
    expect(windowChannel.name).toBe(globalChannel.name)
  })

  it('patches a separate window alias to the same isolated constructor', () => {
    const base = globalThis.BroadcastChannel
    const windowScope: BroadcastChannelScope = { BroadcastChannel: base }
    const scope: BroadcastChannelScope = { BroadcastChannel: base, window: windowScope }
    installBroadcastChannelIsolation(scope)

    const installed = scope.BroadcastChannel
    expect(installed).not.toBe(base)
    expect(installed).toBeDefined()
    expect(windowScope.BroadcastChannel).toBe(installed)
    if (installed !== undefined) {
      expect(track(new installed('comic-pile-auth')).name).toMatch(/^cp-test-realm-.+/)
    }
  })

  it('is idempotent when installed more than once', () => {
    const scope: BroadcastChannelScope = { BroadcastChannel: globalThis.BroadcastChannel }
    installBroadcastChannelIsolation(scope)
    const installed = scope.BroadcastChannel
    expect(installed).toBeDefined()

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

    const ChannelA = scopeA.BroadcastChannel
    const ChannelB = scopeB.BroadcastChannel
    expect(ChannelA).toBeDefined()
    expect(ChannelB).toBeDefined()
    if (ChannelA === undefined || ChannelB === undefined) return
    const channelA = track(new ChannelA('comic-pile-auth'))
    const channelB = track(new ChannelB('comic-pile-auth'))

    expect(channelA.name).toMatch(/^cp-test-realm-.+:comic-pile-auth$/)
    expect(channelB.name).toMatch(/^cp-test-realm-.+:comic-pile-auth$/)
    expect(channelA.name).not.toBe(channelB.name)
  })

  it('restores the isolated constructor after explicit global stubbing', async () => {
    const installed = globalThis.BroadcastChannel
    expect(installed).toBeTypeOf('function')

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
    sender.postMessage('logout')
    await expect(delivery).resolves.toBe('logout')
  })
})
