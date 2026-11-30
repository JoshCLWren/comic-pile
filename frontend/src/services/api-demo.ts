import { defaultHttpClient, type HttpClient } from './httpClient'
import { createNativeV2Client } from '../generated/nativeV2Client'

/**
 * Build the guest demo service bound to an HTTP client.
 *
 * The demo surface is read-only by contract: the guest performs exactly one
 * seeded sample roll and no write endpoint exists, so this client intentionally
 * exposes no mutation method.
 *
 * @param client - HTTP transport used for every demo request.
 * @returns The demo API bound to `client`.
 */
export function createDemoApi(client: HttpClient) {
  const nativeV2 = createNativeV2Client(client)
  type NativeDemoRoll = Awaited<ReturnType<typeof nativeV2.readDemoRoll>>
  return {
    roll: async (): Promise<Omit<NativeDemoRoll, 'format'>> => {
      const roll = await nativeV2.readDemoRoll()
      const withoutFormat = { ...roll }
      // `format` is the inert column being retired. Deleting it from the shallow
      // copy leaves every remaining generated response field unchanged, whether
      // or not the checked-in generated type still declares the key.
      Reflect.deleteProperty(withoutFormat, 'format')
      return withoutFormat
    },
  }
}

/** Demo service surface the guest demo page depends on. */
export type DemoApi = ReturnType<typeof createDemoApi>

export const demoApi = createDemoApi(defaultHttpClient())
