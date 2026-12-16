import { afterEach, describe, expect, it, vi } from 'vitest'
import { createRealmBroadcastChannelClass } from './testUtils/broadcastChannelIsolation'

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

async function settleBroadcastDelivery(): Promise<void> {
  await new Promise(resolve => setTimeout(resolve, 50))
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
    await settleBroadcastDelivery()

    expect(aReceived).toEqual([{ type: 'logout', realm: 'a' }])
    expect(bReceived).toEqual([{ type: 'logout', realm: 'b' }])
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
