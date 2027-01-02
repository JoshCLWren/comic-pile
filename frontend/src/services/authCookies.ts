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

function parseAccessTokenClaims(encodedPayload: string): AccessTokenClaims | null {
  const claims: AccessTokenClaims = JSON.parse(encodedPayload)
  return { exp: Number.isFinite(claims.exp) ? claims.exp : undefined, sub: claims.sub }
}

/** Decode a JWT payload as UTF-8; null for opaque or malformed tokens. */
function readAccessTokenClaims(token: string): AccessTokenClaims | null {
  const payload = token.split('.')[1]
  if (!payload) {
    return null
  }

  try {
    const padded = payload
      .replace(/-/g, '+')
      .replace(/_/g, '/')
      .padEnd(Math.ceil(payload.length / 4) * 4, '=')
    const bytes = Uint8Array.from(atob(padded), (character) => character.charCodeAt(0))
    return parseAccessTokenClaims(new TextDecoder().decode(bytes))
  } catch {
    return null
  }
}

/**
 * The reader a token names. Used only to match data already on this device to
 * the stored session; the server stays the authority on the token.
 */
export function readAccessTokenSubject(token: string): string | null {
  return readAccessTokenClaims(token)?.sub ?? null
}

/**
 * Read one wire-format cookie value from `document.cookie`.
 *
 * @param name - Cookie name.
 * @returns The raw value, or null without a DOM or when the cookie is absent.
 */
function rawCookieValue(name: string): string | null {
  if (typeof document === 'undefined' || !document.cookie) {
    return null
  }

  const prefix = `${encodeURIComponent(name)}=`
  for (const cookie of document.cookie.split('; ')) {
    if (cookie.startsWith(prefix)) {
      return cookie.slice(prefix.length)
    }
  }

  return null
}

/** Decode a cookie value for clients which use percent-encoded credentials. */
export function getCookieValue(name: string): string | null {
  const raw = rawCookieValue(name)
  return raw === null ? null : decodeURIComponent(raw)
}

/**
 * Whether the server last issued a session.
 *
 * @returns True only for the exact marker issued alongside the refresh cookie.
 */
export function hasSessionHint(): boolean {
  return rawCookieValue(SESSION_HINT_COOKIE) === '1'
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
  const claims = readAccessTokenClaims(token)
  return claims?.exp !== undefined && claims.exp * 1000 <= Date.now()
}
