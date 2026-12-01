import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import type { CustomCBL } from './api-custom-cbl'

export type StoryArcGroup = components['schemas']['StoryArcGroup']
export type StoryArcGroupList = components['schemas']['StoryArcGroupList']
export type StoryArcGroupMember = components['schemas']['StoryArcGroupMember']
export type StoryArcReadingListCreate = components['schemas']['StoryArcReadingListCreate']

/** Bounded pagination accepted by the story-arc group listing. */
export interface StoryArcGroupPage {
  page_size?: number
  page_token?: string | null
}

/**
 * Build the story-arc service bound to an HTTP client.
 *
 * The create operation is deliberately an explicit reviewed write: callers must
 * pass the revision they previewed and `confirm: true` before a Reading List is
 * created. The returned list is the canonical Reading List editor resource.
 *
 * @param client - HTTP transport used for every story-arc request.
 * @returns The story-arc API bound to `client`.
 */
export function createStoryArcsApi(client: HttpClient) {
  return {
    listGroups: (page: StoryArcGroupPage = {}) =>
      client.get<StoryArcGroupList>('/v2/storyArcGroups', { params: page }),
    createReadingList: (payload: StoryArcReadingListCreate) =>
      client.post<CustomCBL>('/v2/storyArcGroups:createReadingList', payload),
  }
}

export const storyArcsApi = createStoryArcsApi(defaultHttpClient())
