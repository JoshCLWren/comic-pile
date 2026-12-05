import { get } from './http'
import type { AmbientScenesResponse } from '../types'

export function fetchAmbientScenes(): Promise<AmbientScenesResponse> {
  return get<AmbientScenesResponse>('/api/v2/creators/ambient-scenes')
}
