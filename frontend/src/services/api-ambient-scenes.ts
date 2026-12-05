import { defaultHttpClient } from './httpClient'

export type AmbientSceneIssue = {
  issue_id: number
  issue_number: string
  thread_id: number
  thread_title: string
  effective_rating: number | null
  cover_image_url: string
}

export type AmbientScene = {
  kind: 'creator' | 'collection' | string
  creator_key: string | null
  creator_name: string | null
  average_rating: number | null
  rated_count: number
  coverage_note: string | null
  issues: AmbientSceneIssue[]
}

export type AmbientScenesResponse = {
  scenes: AmbientScene[]
}

export function fetchAmbientScenes(): Promise<AmbientScenesResponse> {
  return defaultHttpClient()
    .get<AmbientScenesResponse>('/api/v2/creators/ambient-scenes')
    .then((response) => response.data)
}