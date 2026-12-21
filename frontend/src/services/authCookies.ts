/**
 * Session bookkeeping shared by the API client and the auth bootstrap (#7622).
 *
 * The server sets a non-secret, readable `cp_session` hint beside the HttpOnly
 * refresh cookie. The hint is never proof of a session: it only decides
 * whether a cold boot with no stored access token should probe at all.
 */

/** Readable session hint cookie; holds no credential. */
export const SESSION_HINT_COOKIE = 'cp_session'

/** Claims understood from the access-token payload at the browser boundary. */
export interface AccessTokenClaims {
  alg?: string
  typ?: string
  sub?: string
  exp?: number
}

function isAccessTokenClaims(value: unknown): value is AccessTokenClaims {
  if (typeof value !== 'object' || value === null) return false
  if ('alg' in value && typeof value.alg !== 'string') return false
  if ('typ' in value && typeof value.typ !== 'string') return false
  if ('sub' in value && typeof value.sub !== 'string') return false
  return !('exp' in value) || typeof value.exp === 'number'
}

/**
 * Read one cookie value from `document.cookie`.
 *
 * @param name - Cookie name.
 * @returns The decoded value, or null without a DOM or when the cookie is absent.
 */
export function getCookieValue(name: string): string | null {
  if (typeof document === 'undefined' || !document.cookie) {
    return null
  }

  const prefix = `${encodeURIComponent(name)}=`
  for (const cookie of document.cookie.split('; ')) {
    if (cookie.startsWith(prefix)) {
      return decodeURIComponent(cookie.slice(prefix.length))
    }
  }

  return null
}

/**
 * Whether the server last issued a session.
 *
 * @returns True when the non-secret hint cookie is present.
 */
export function hasSessionHint(): boolean {
  return getCookieValue(SESSION_HINT_COOKIE) !== null
}

/** Drop the hint locally when the session ends or refresh is rejected. */
export function clearSessionHint(): void {
  if (typeof document === 'undefined') {
    return
  }
  document.cookie = `${SESSION_HINT_COOKIE}=; Path=/; Max-Age=0; SameSite=Lax`
}

/**
 * Whether a JWT access token's `exp` is in the past.
 *
 * Opaque or malformed tokens are treated as unexpired: the server remains the
 * authority, and this helper only avoids a guaranteed 401 probe.
 *
 * @param token - Access token as issued by the API.
 * @returns True only when a decodable `exp` claim has already passed.
 */
export function isAccessTokenExpired(token: string): boolean {
  const payload = token.split('.')[1]
  if (!payload) {
    return false
  }

  try {
    const padded = payload
      .replace(/-/g, '+')
      .replace(/_/g, '/')
      .padEnd(Math.ceil(payload.length / 4) * 4, '=')
    const claims: unknown = JSON.parse(atob(padded))
    if (!isAccessTokenClaims(claims)) return false
    return claims.exp !== undefined && claims.exp * 1000 <= Date.now()
  } catch {
    return false
  }
}
