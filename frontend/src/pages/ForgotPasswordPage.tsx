import type { FormEvent } from 'react'
import axios from 'axios'
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { CheckCircleIcon } from '@heroicons/react/24/outline'
import { authApi } from '../services/api-auth'
import { isNonEmptyString } from '../utils/runtimeChecks'
import PublicAuthShell, { PublicFormError, PublicPrimaryButton } from '../components/public/PublicAuthShell'

// FastAPI reports a successful-but-pessimistic 200 for unknown accounts, so any
// error here is transport-level. A 422 carries a structured `detail` list
// instead of a string, which must never be rendered as a React child.
function readErrorMessage(err: unknown): string | null {
  if (!axios.isAxiosError<{ detail?: unknown }>(err)) {
    return null
  }
  return isNonEmptyString(err.response?.data?.detail) ? err.response.data.detail : null
}

export default function ForgotPasswordPage() {
  const [email, setEmail] = useState('')
  const [error, setError] = useState('')
  const [isLoading, setIsLoading] = useState(false)
  const [isSubmitted, setIsSubmitted] = useState(false)

  const validateEmail = (emailValue: string) => {
    return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(emailValue)
  }

  const validateForm = () => {
    if (!email.trim()) {
      setError('Email is required')
      return false
    }
    if (!validateEmail(email)) {
      setError('Please enter a valid email address')
      return false
    }
    return true
  }

  const handleSubmit = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    setError('')

    if (!validateForm()) {
      return
    }

    setIsLoading(true)

    try {
      await authApi.forgotPassword({ email: email.trim() })
      setIsSubmitted(true)
    } catch (err: unknown) {
      const detail = readErrorMessage(err)
      if (detail) {
        setError(detail)
      } else if (axios.isAxiosError(err) && err.response?.status === 429) {
        setError('Too many requests. Please wait a moment and try again.')
      } else {
        setError('Request failed. Please try again.')
      }
    } finally {
      setIsLoading(false)
    }
  }

  return (
    <PublicAuthShell
      title="Forgot Password"
      description="Enter your account email and we'll send a reset link if an account exists."
      footer={
        <p>
          Back to{' '}
          <Link to="/login" className="rounded font-bold text-[var(--theme-primary-action)] underline-offset-2 hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]">
            Sign In
          </Link>
        </p>
      }
    >
      {!isSubmitted ? (
        <form noValidate onSubmit={handleSubmit} className="space-y-5">
          <div className="space-y-2">
            <label htmlFor="email" className="block text-sm font-medium text-[var(--theme-text-primary)]">
              Email
            </label>
            <input
              id="email"
              type="email"
              name="email"
              autoComplete="email"
              required
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              className="form-control h-12 w-full rounded-xl px-4 text-sm"
              placeholder="you@example.com"
              disabled={isLoading}
            />
          </div>

          {error && <PublicFormError>{error}</PublicFormError>}

          <PublicPrimaryButton disabled={isLoading}>
            {isLoading ? 'Sending...' : 'Send Reset Link'}
          </PublicPrimaryButton>
        </form>
      ) : (
        <div className="space-y-5 text-center">
          <div className="space-y-3">
            <div className="mx-auto flex h-14 w-14 items-center justify-center rounded-full bg-[var(--theme-success)]/15">
              <CheckCircleIcon className="h-7 w-7 text-[var(--theme-success)]" aria-hidden="true" />
            </div>
            <h2 className="text-xl font-bold text-[var(--theme-text-primary)]">Check your email</h2>
            <p className="text-sm text-[var(--theme-text-muted)]">
              If an account exists for <strong>{email}</strong>, a password reset link has been sent.
            </p>
            <p className="text-xs text-[var(--theme-text-muted)]">
              The link expires in 30 minutes. If you don't see the email, check your spam folder.
            </p>
          </div>

          <div className="space-y-3 border-t border-[var(--theme-border)] pt-4">
            <Link
              to="/login"
              className="flex h-12 w-full items-center justify-center rounded-xl bg-[var(--theme-primary-action)] text-sm font-bold text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] focus:outline-none focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
            >
              Back to Sign In
            </Link>
            <p className="text-xs text-[var(--theme-text-muted)]">
              Remember your password?{' '}
              <Link to="/login" className="rounded font-bold text-[var(--theme-primary-action)] underline-offset-2 hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]">
                Sign in
              </Link>
            </p>
          </div>
        </div>
      )}
    </PublicAuthShell>
  )
}
