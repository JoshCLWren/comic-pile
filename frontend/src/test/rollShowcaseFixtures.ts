import type { Page } from '@playwright/test'

function rollCoverUrl(issueId: number): string {
  return `https://cdn.example.test/covers/${issueId}.svg`
}

export function makeRollShowcaseResponse(mikeCoverCount = 6) {
  const scene = (
    creatorKey: string,
    displayName: string,
    averageRating: number,
    ratingsCount: number,
    issueBase: number,
    seriesTitle: string,
    scoreFor: (index: number) => number,
    issueCount: number,
    creditedRoles: string[],
  ) => ({
    canonical_creator_key: creatorKey,
    display_name: displayName,
    average_rating: averageRating,
    ratings_count: ratingsCount,
    credited_roles: creditedRoles,
    coverage: { status: 'complete', rated_issue_count: ratingsCount, unrated_attributed_issue_count: 0 },
    issues: Array.from({ length: issueCount }, (_, index) => ({
      issue_id: issueBase + index,
      issue_number: String(index + 1),
      thread_id: Math.floor(issueBase / 100),
      thread_title: seriesTitle,
      effective_rating: scoreFor(index),
      cover_url: rollCoverUrl(issueBase + index),
    })),
  })
  return {
    scenes: [
      scene('creator:9', 'Mike Chiarello', 9.2, 14, 101, 'Daredevil', (index) => 9.5 - index * 0.2, mikeCoverCount, ['writer', 'artist']),
      scene('creator:2', 'Jeff Lemire', 7.1, 20, 201, 'Animal Man', (index) => 7.5 - index * 0.1, 15, ['writer']),
    ],
    fallback: { issues: [] },
    seed: 1,
    next_page_token: null,
  }
}

export async function installCoverRoutes(
  page: Page,
  failIssueId?: number,
  cover: { fill: string; ink: string } = { fill: '#334455', ink: 'white' },
): Promise<string[]> {
  const requests: string[] = []
  await page.route('**/covers/**', async (route) => {
    const url = route.request().url()
    requests.push(url)
    const issueId = Number(url.match(/covers\/(\d+)\.svg/)?.[1] ?? 0)
    if (issueId === failIssueId) {
      await route.fulfill({ status: 404, body: '' })
      return
    }
    await route.fulfill({
      status: 200,
      contentType: 'image/svg+xml',
      body: `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="${cover.fill}"/><text x="20" y="160" fill="${cover.ink}" font-size="24">${issueId}</text></svg>`,
    })
  })
  return requests
}
