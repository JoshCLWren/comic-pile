import { describe, expect, it } from 'vitest'
import { createBugReportsApi, type BugReportCreatePayload } from '../services/api-bug-reports'
import { createHttpClientStub } from './httpClientStub'

const payload = {
  report_type: 'bug',
  title: 'The Roll button is missing',
  description: 'Opened Roll after dismissing the rating panel.',
} satisfies BugReportCreatePayload

describe('bugReportsApi.create', () => {
  it('posts to the canonical collection and returns the created receipt', async () => {
    const client = createHttpClientStub()
    const receipt = {
      name: 'bugReports/42',
      id: '42',
      issue_url: 'https://github.com/example/comic-pile/issues/42',
    }
    client.post.mockResolvedValueOnce(receipt)

    await expect(createBugReportsApi(client).create(payload)).resolves.toEqual(receipt)
    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/bugReports', payload)
  })

  it('passes a feature report and its browser diagnostics through unchanged', async () => {
    const client = createHttpClientStub()
    const feature = {
      ...payload,
      report_type: 'feature',
      diagnostics: {
        timestamp: '2026-12-01T12:00:00Z',
        url: 'https://example.test/roll',
        userAgent: 'test-browser',
        screen: { width: 390, height: 844, pixelRatio: 2 },
        viewport: { width: 390, height: 844 },
        scroll: { x: 0, y: 120 },
        performance: { domContentLoaded: 100, loadComplete: null },
        errors: [],
      },
    } satisfies BugReportCreatePayload

    await createBugReportsApi(client).create(feature)
    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/bugReports', feature)
  })

  it('preserves a rate-limit rejection and its retry header', async () => {
    const client = createHttpClientStub()
    const error = {
      response: {
        status: 429,
        data: { detail: 'Try again in one minute.' },
        headers: { 'retry-after': '60' },
      },
    }
    client.post.mockRejectedValueOnce(error)

    await expect(createBugReportsApi(client).create(payload)).rejects.toBe(error)
    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/bugReports', payload)
  })
})
