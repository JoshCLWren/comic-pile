import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createComicTextureAtlas } from '../components/diceComicAtlas'
import { getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import { resolveDiceFaceArt } from '../components/diceFaceArt'
import { setDefaultHttpClient, type HttpClient } from '../services/httpClient'
import { cast } from '../utils/cast'
import {
  coverUrlForDisplay,
  getCoverImage,
  resetCoverImageCacheForTests,
} from '../utils/coverImageSource'

const proxyGet = vi.fn((_url: string, _config: { params: { url: string } }) => new Promise<Blob>(() => {}))

function coverFor(face: number): string {
  return `https://comicvine.gamespot.com/a/uploads/original/1/${face}/${face}-cover.jpg`
}

beforeEach(() => {
  resetCoverImageCacheForTests()
  proxyGet.mockClear()
  setDefaultHttpClient(cast<HttpClient>({ get: proxyGet }))
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(cast<CanvasRenderingContext2D>({
    fillRect: vi.fn(),
    strokeRect: vi.fn(),
    fillText: vi.fn(),
    drawImage: vi.fn(),
    save: vi.fn(),
    restore: vi.fn(),
    beginPath: vi.fn(),
    rect: vi.fn(),
    clip: vi.fn(),
  }))
})

describe('die atlas cover transport (#6104)', () => {
  it('requests the authenticated proxy for every face even when the cards already warmed the same URLs', () => {
    const art = [1, 2, 3, 4].map((face) => ({
      face,
      issueId: face,
      threadId: 10 + face,
      coverUrl: coverFor(face),
      identityLabel: `Issue #${face}`,
    }))
    // The card list renders the compact variant through a plain display image first.
    for (const item of art) {
      getCoverImage(coverUrlForDisplay(item.coverUrl, 'compact') ?? item.coverUrl)
    }
    expect(proxyGet).not.toHaveBeenCalled()

    createComicTextureAtlas(4, getDiceRenderConfigForSides(4), resolveDiceFaceArt(art, 4))

    expect(proxyGet).toHaveBeenCalledTimes(4)
    const requested = proxyGet.mock.calls.map((call) => call[1].params.url)
    expect(requested.sort()).toEqual(
      art.map((item) => coverUrlForDisplay(item.coverUrl, 'compact')).sort(),
    )
  })
})
