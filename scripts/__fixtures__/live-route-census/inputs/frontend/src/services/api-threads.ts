import {client} from './client'

export const threadsApi = {
  setArchived: (id: number) => client.post(`/v1/threads/${id}/set-archived`),
  listStale: () => client.get('/v1/threads/stale'),
  listV2: () => client.get('/v2/threads'),
}
