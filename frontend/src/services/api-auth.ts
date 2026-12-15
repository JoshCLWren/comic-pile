import type { components } from '../generated/openapi'
import { defaultHttpClient, type ApiRequestConfig, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

type Schemas = components['schemas']

export type LoginRequest = Schemas['LoginRequest']
export type RegisterRequest = Schemas['RegisterRequest']
export type TokenResponse = Schemas['TokenResponse']
export type UserResponse = Schemas['UserResponse']
export type ForgotPasswordRequest = Schemas['ForgotPasswordRequest']
export type ResetPasswordRequest = Schemas['ResetPasswordRequest']
export type PasswordResetResponse = Schemas['PasswordResetResponse']

/**
 * Build the auth service bound to an HTTP client (#6755).
 *
 * Every call is a typed operation from the generated contract, so a request or
 * response that drifts from the Rust handlers fails type checking. The session
 * plumbing (refresh, CSRF, retry, redirect) stays in the `api.ts` interceptors:
 * `AUTH_ENDPOINT_PATHS` and `SENSITIVE_AUTH_BODY_PATHS` there still skip CSRF
 * and redact the single-use reset secrets from error logging.
 *
 * @param client - HTTP transport used for every auth request.
 * @returns The auth API bound to `client`.
 */
export function createAuthApi(client: HttpClient) {
  return {
    login: (body: LoginRequest) =>
      typedOperation(client, 'post', '/api/v2/auth/login', { body }),
    register: (body: RegisterRequest) =>
      typedOperation(client, 'post', '/api/v2/auth/register', { body }),
    /** Sign out without the login redirect: the caller clears local state either way. */
    logout: () =>
      typedOperation(client, 'post', '/api/v2/auth/logout', { config: { skipAuthRedirect: true } }),
    forgotPassword: (body: ForgotPasswordRequest) =>
      typedOperation(client, 'post', '/api/v2/auth/forgot-password', { body }),
    resetPassword: (body: ResetPasswordRequest) =>
      typedOperation(client, 'post', '/api/v2/auth/reset-password', { body }),
    /**
     * Read the current user for session validation/hydration.
     *
     * Transport flags stay with the caller: AuthProvider passes
     * `skipAuthRefresh` so its own single-refresh recovery owns retries,
     * plus `skipAuthRedirect` and a bounded `timeout`.
     */
    me: (config?: ApiRequestConfig) =>
      typedOperation(client, 'get', '/api/v2/auth/me', { config }),
  }
}

export const authApi = createAuthApi(defaultHttpClient())
