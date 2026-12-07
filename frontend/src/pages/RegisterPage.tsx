import type { FormEvent } from 'react'
import axios from 'axios'
import { useState } from 'react'
import { useNavigate, Link } from 'react-router-dom'
import api from '../services/api'
import type { AuthTokens } from '../types'
import { useAuth } from '../App'
import { markReturningVisitor } from '../utils/returningVisitor'
import PublicAuthShell, { PublicFormError, PublicPrimaryButton } from '../components/public/PublicAuthShell'

export default function RegisterPage() {
  const { login } = useAuth()
  const [username, setUsername] = useState('')
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState('')
  const [isLoading, setIsLoading] = useState(false)
  const navigate = useNavigate()

  const validateEmail = (emailValue: string) => {
    return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(emailValue)
  }

  const validateForm = () => {
    if (!username.trim()) {
      setError('Username is required')
      return false
    }
    if (username.includes('@')) {
      setError("Username cannot contain an '@' character")
      return false
    }
    if (!email.trim()) {
      setError('Email is required')
      return false
    }
    if (!validateEmail(email)) {
      setError('Please enter a valid email address')
      return false
    }
    if (!password.trim()) {
      setError('Password is required')
      return false
    }
    if (password.length < 6) {
      setError('Password must be at least 6 characters')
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
      const response = await api.post<AuthTokens, { username: string; email: string; password: string }>(
        '/v2/auth/register',
        { username: username.trim(), email: email.trim(), password },
      )
      await login(response.access_token)
      markReturningVisitor()
      navigate('/')
    } catch (err: unknown) {
      if (axios.isAxiosError<{ detail?: string }>(err) && err.response?.data?.detail) {
        setError(err.response.data.detail)
      } else if (axios.isAxiosError(err) && err.response?.status === 409) {
        setError('An account with this email already exists')
      } else {
        setError('Registration failed. Please try again.')
      }
    } finally {
      setIsLoading(false)
    }
  }

  return (
    <PublicAuthShell
      title="Create Account"
      description="Welcome to Comic Pile. Start your dice-rolling journey."
      footer={
        <p>
          Already have an account?{' '}
          <Link to="/login" className="rounded font-bold text-[var(--theme-primary-action)] underline-offset-2 hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]">
            Sign in
          </Link>
        </p>
      }
    >
      <form onSubmit={handleSubmit} className="space-y-5">
        <div className="space-y-4">
          <div className="space-y-2">
            <label htmlFor="username" className="block text-sm font-medium text-[var(--theme-text-primary)]">
              Username
            </label>
            <p id="username-hint" className="text-xs text-[var(--theme-text-dim)]">What you use to sign in.</p>
            <input
              id="username"
              type="text"
              name="username"
              aria-describedby="username-hint"
              autoComplete="username"
              required
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              className="form-control h-12 w-full rounded-xl px-4 text-sm"
              placeholder="Choose a username"
            />
          </div>

          <div className="space-y-2">
            <label htmlFor="email" className="block text-sm font-medium text-[var(--theme-text-primary)]">
              Email
            </label>
            <p id="email-hint" className="text-xs text-[var(--theme-text-dim)]">
              Recovery and contact identity — used for password recovery, never to sign in.
            </p>
            <input
              id="email"
              type="email"
              name="email"
              aria-describedby="email-hint"
              autoComplete="email"
              required
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              className="form-control h-12 w-full rounded-xl px-4 text-sm"
              placeholder="you@example.com"
            />
          </div>

          <div className="space-y-2">
            <label htmlFor="password" className="block text-sm font-medium text-[var(--theme-text-primary)]">
              Password
            </label>
            <p id="password-hint" className="text-xs text-[var(--theme-text-dim)]">Minimum 6 characters.</p>
            <input
              id="password"
              type="password"
              name="password"
              aria-describedby="password-hint"
              autoComplete="new-password"
              required
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              className="form-control h-12 w-full rounded-xl px-4 text-sm"
              placeholder="Min 6 characters"
            />
          </div>
        </div>

        {error && <PublicFormError>{error}</PublicFormError>}

        <PublicPrimaryButton disabled={isLoading}>
          {isLoading ? 'Creating account...' : 'Create Account'}
        </PublicPrimaryButton>
      </form>
    </PublicAuthShell>
  )
}
