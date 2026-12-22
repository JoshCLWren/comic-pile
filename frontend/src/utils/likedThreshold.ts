/** Matches the default returned by GET /api/v2/users/me/preferences. */
export const defaultLikedThreshold = 4

export function queueConsequence(rating: number, likedThreshold: number): string {
  return rating >= likedThreshold
    ? 'Moves this series to the front of the queue.'
    : 'Moves this series beyond the next roll range.'
}
