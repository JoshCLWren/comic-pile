/* Authentication types (#7424). */

export interface AuthUser {
  id?: number;
  username: string;
  email?: string;
  /** Present when `/v2/auth/me` reports it; gates admin-only tag controls. */
  is_admin?: boolean;
}

export interface AuthTokens {
  access_token: string;
  refresh_token: string;
}
