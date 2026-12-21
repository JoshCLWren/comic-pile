import axios from 'axios'
import { beforeEach, afterEach, expect, vi } from 'vitest'
import api from '../services/api'
import type { ReleaseListResponse } from '../services/api-releases'

const originalAdapter = api.defaults.adapter
export const servePage = vi.fn<(limit: string | null, cursor: string | null) => Promise<ReleaseListResponse>>()

beforeEach(() => {
  servePage.mockReset()
  api.defaults.adapter = async config => {
    const uri = new URL(axios.getUri(config), 'http://comicpile.test')
    expect([config.method, uri.pathname]).toEqual(['get', '/api/v2/releases'])
    const data = await servePage(uri.searchParams.get('limit'), uri.searchParams.get('cursor'))
    return { config, data, status: 200, statusText: 'OK', headers: {} }
  }
})

afterEach(() => { api.defaults.adapter = originalAdapter })
