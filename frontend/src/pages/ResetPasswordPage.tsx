import type { FormEvent } from 'react'
import axios from 'axios'
import { useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { authApi } from '../services/api-auth'
import { isNonEmptyString, isString } from '../utils/runtimeChecks'
import PublicAuthShell, { PublicFormError, PublicPrimaryButton } from '../components/public/PublicAuthShell'

const INVALID_LINK_MESSAGE =
  'This reset link has expired or was already used. Please request a new one.'

// The backend answers every rejected token with the same enumeration-safe 400,
// and a 422 carries a structured `detail` list rather than a string. Rendering
// a non-string detail would crash the page, so only strings are surfaced.
function readInvalidLinkError(err: unknown): string | null {
  if (!axios.isAxiosError<{ detail?: unknown }>(err)) {
    return null
  }
  if (err.response?.status === 400) {
    return INVALID_LINK_MESSAGE
  }
  const detail = err.response?.data?.detail
  if (!isString(detail)) {
    return null
  }
  if (/\b(expired|used|superseded|invalid)\b/i.test(detail)) {
    return INVALID_LINK_MESSAGE
  }
  return isNonEmptyString(detail) ? detail : null
}

export default function ResetPasswordPage() {
  const [searchParams] = useSearchParams()
  const token = searchParams.get('token')
  const [password, setPassword] = useState('')
  const [confirmPassword, setConfirmPassword] = useState('')
  const [error, setError] = useState('')
  const [isLoading, setIsLoading] = useState(false)
  const [isSuccess, setIsSuccess] = useState(false)

  const validateForm = () => {
    if (!password) {
      setError('Password is required')
      return false
    }
    if (password.length < 6) {
      setError('Password must be at least 6 characters')
      return false
    }
    if (password !== confirmPassword) {
      setError('Passwords do not match')
      return false
    }
    return true
  }

  const handleSubmit = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    setError('')

    if (!token) {
      return
    }

    if (!validateForm()) {
      return
    }

    setIsLoading(true)

    try {
      await authApi.resetPassword({ token, new_password: password })
      setIsSuccess(true)
    } catch (err: unknown) {
      setError(readInvalidLinkError(err) ?? 'Reset failed. Please try again.')
    } finally {
      setIsLoading(false)
    }
  }

  if (!token) {
    return (
      <PublicAuthShell
        title="Reset Password"
        footer={<p>Back to <Link to="/login" className="text-[var(--theme-primary-action)] hover:opacity-80 font-bold transition-opacity">Sign In</Link></p>}
      >
        <div className="space-y-5 text-center">
          <div className="space-y-3">
            <div className="mx-auto flex h-14 w-14 items-center justify-center rounded-full bg-[var(--theme-danger)]/15">
              <svg className="h-7 w-7 text-[var(--theme-danger)]" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true">
                <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M12 9v2m0 4h.01m-6.938 4h13.856c1.54 0 2.502-1.667 1.732-3L13.732 4c-.77-1.333-2.694-1.333-3.464 0L3.34 16c-.77 1.333.192 3 1.732 3z" />
              </svg>
            </div>
            <h2 className="text-xl font-bold text-[var(--theme-text-primary)]">Invalid Reset Link</h2>
            <p className="text-sm text-[var(--theme-text-muted)]">
              This password reset link is invalid, has expired, or has already been used.
            </p>
          </div>
          <div className="space-y-3 border-t border-[var(--theme-border)] pt-4">
            <Link
              to="/forgot-password"
              className="flex h-12 w-full items-center justify-center rounded-xl bg-[var(--theme-primary-action)] text-sm font-bold text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] focus:outline-none focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
            >
              Request New Reset Link
            </Link>
          </div>
        </div>
      </PublicAuthShell>
    )
  }

  if (isSuccess) {
    return (
      <PublicAuthShell
        title="Reset Password"
        footer={<p>Back to <Link to="/login" className="text-[var(--theme-primary-action)] hover:opacity-80 font-bold transition-opacity">Sign In</Link></p>}
      >
        <div className="space-y-5 text-center">
          <div className="space-y-3">
            <div className="mx-auto flex h-14 w-14 items-center justify-center rounded-full bg-[var(--theme-success)]/15">
              <svg className="h-7 w-7 text-[var(--theme-success)]" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true">
                <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M5 13l4 4L19 7" />
              </svg>
            </div>
            <h2 className="text-xl font-bold text-[var(--theme-text-primary)]">Password Reset Successfully</h2>
            <p className="text-sm text-[var(--theme-text-muted)]">
              Your password has been updated. All existing sessions have been revoked.
            </p>
            <p className="text-xs text-[var(--theme-text-muted)]">
              Please sign in with your username and new password.
            </p>
          </div>
          <div className="border-t border-[var(--theme-border)] pt-4">
            <Link
              to="/login"
              className="flex h-12 w-full items-center justify-center rounded-xl bg-[var(--theme-primary-action)] text-sm font-bold text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] focus:outline-none focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
            >
              Sign In with New Password
            </Link>
          </div>
        </div>
      </PublicAuthShell>
    )
  }

  return (
    <PublicAuthShell
      title="Reset Password"
      description="Enter your new password below. Minimum 6 characters."
      footer={<p>Back to <Link to="/login" className="text-[var(--theme-primary-action)] hover:opacity-80 font-bold transition-opacity">Sign In</Link></p>}
    >
      <form noValidate onSubmit={handleSubmit} className="space-y-5">
        <div className="space-y-4">
          <div className="space-y-2">
            <label htmlFor="password" className="block text-sm font-medium text-[var(--theme-text-primary)]">
              New Password
            </label>
            <input
              id="password"
              type="password"
              name="password"
              autoComplete="new-password"
              required
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              className="form-control h-12 w-full rounded-xl px-4 text-sm"
              placeholder="Min 6 characters"
              disabled={isLoading}
            />
          </div>

          <div className="space-y-2">
            <label htmlFor="confirmPassword" className="block text-sm font-medium text-[var(--theme-text-primary)]">
              Confirm New Password
            </label>
            <input
              id="confirmPassword"
              type="password"
              name="confirmPassword"
              autoComplete="new-password"
              required
              value={confirmPassword}
              onChange={(e) => setConfirmPassword(e.target.value)}
              className="form-control h-12 w-full rounded-xl px-4 text-sm"
              placeholder="Re-enter password"
              disabled={isLoading}
            />
          </div>
        </div>

        {error && <PublicFormError>{error}</PublicFormError>}

        <PublicPrimaryButton disabled={isLoading}>
          {isLoading ? 'Resetting...' : 'Reset Password'}
        </PublicPrimaryButton>
      </form>
    </PublicAuthShell>
  )
}
