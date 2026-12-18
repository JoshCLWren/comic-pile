import type { components, paths } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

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
    listGroups: (page: StoryArcGroupPage = {}) => {
      const query: NonNullable<paths['/api/v2/storyArcGroups']['get']['parameters']['query']> = {}
      if (page.page_size !== undefined) query.page_size = page.page_size
      if (page.page_token !== undefined && page.page_token !== null) {
        query.page_token = page.page_token
      }
      return typedOperation(client, 'get', '/api/v2/storyArcGroups', { query })
    },
    createReadingList: (payload: StoryArcReadingListCreate) =>
      typedOperation(client, 'post', '/api/v2/storyArcGroups:createReadingList', { body: payload }),
  }
}

export const storyArcsApi = createStoryArcsApi(defaultHttpClient())
