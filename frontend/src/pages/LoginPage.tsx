import type { FormEvent } from 'react'
import axios from 'axios'
import { useState } from 'react'
import { useNavigate, Link } from 'react-router-dom'
import api from '../services/api'
import type { AuthTokens } from '../types'
import { useAuth } from '../App'
import { isReturningVisitor, markReturningVisitor } from '../utils/returningVisitor'
import PublicAuthShell, { PublicFormError, PublicPrimaryButton } from '../components/public/PublicAuthShell'

export default function LoginPage() {
  const { login } = useAuth()
  const [isReturning] = useState<boolean>(() => isReturningVisitor())
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState('')
  const [isLoading, setIsLoading] = useState(false)
  const navigate = useNavigate()

  const validateForm = () => {
    if (!username.trim()) {
      setError('Username is required')
      return false
    }
    if (username.includes('@')) {
      setError('Sign in with your username, not your email.')
      return false
    }
    if (!password.trim()) {
      setError('Password is required')
      return false
    }
    // Sign-in is deliberately not minimum-gated: the API's UserLoginRequest
    // accepts any non-empty password so accounts created before the register
    // minimum (#3103) can still authenticate. The six-character minimum lives
    // only on the paths that set a password (register, reset). See #3165.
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
      const response = await api.post<AuthTokens, { username: string; password: string }>('/v2/auth/login', {
        username: username.trim(),
        password,
      })
      await login(response.access_token)
      markReturningVisitor()
      navigate('/')
    } catch (err: unknown) {
      if (axios.isAxiosError<{ detail?: string }>(err) && err.response?.data?.detail) {
        setError(err.response.data.detail)
      } else if (axios.isAxiosError(err) && err.response?.status === 401) {
        setError('Invalid username or password')
      } else {
        setError('Login failed. Please try again.')
      }
    } finally {
      setIsLoading(false)
    }
  }

  return (
    <PublicAuthShell
      title={isReturning ? 'Welcome Back' : 'Welcome to Comic Pile'}
      description={isReturning
        ? 'An open-source, dice-driven comic reading tracker. Sign in to continue your journey.'
        : 'An open-source, dice-driven comic reading tracker. Sign in or create an account to start your journey.'}
      footer={
        <>
          <p>
            New to Comic Pile?{' '}
            <Link to="/register" className="rounded font-bold text-[var(--theme-primary-action)] underline-offset-2 hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]">
              Create an account
            </Link>
          </p>
          <p className="text-xs">
            Comic Pile is MIT-licensed and built in public.{' '}
            <a
              href="https://github.com/JoshCLWren/comic-pile"
              target="_blank"
              rel="noreferrer"
              className="rounded font-bold text-[var(--theme-primary-action)] underline-offset-2 hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              View the source on GitHub
            </a>
          </p>
        </>
      }
    >
      <form onSubmit={handleSubmit} className="space-y-5">
        <div className="space-y-4">
          <div className="space-y-2">
            <label htmlFor="username" className="block text-sm font-medium text-[var(--theme-text-primary)]">
              Username
            </label>
            <p className="text-xs text-[var(--theme-text-muted)]">Use your username, not email.</p>
            <input
              id="username"
              type="text"
              name="username"
              autoComplete="username"
              required
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              className="form-control h-12 w-full rounded-xl px-4 text-sm"
              placeholder="Enter your username"
            />
          </div>

          <div className="space-y-2">
            <label htmlFor="password" className="block text-sm font-medium text-[var(--theme-text-primary)]">
              Password
            </label>
            <input
              id="password"
              type="password"
              name="password"
              autoComplete="current-password"
              required
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              className="form-control h-12 w-full rounded-xl px-4 text-sm"
              placeholder="••••••••"
            />
          </div>
        </div>

        {error && <PublicFormError>{error}</PublicFormError>}

        <PublicPrimaryButton disabled={isLoading}>
          {isLoading ? 'Signing in...' : 'Sign In'}
        </PublicPrimaryButton>

        <p className="text-center">
          <Link
            to="/forgot-password"
            className="rounded text-sm font-medium text-[var(--theme-primary-action)] underline-offset-2 hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            Forgot password?
          </Link>
        </p>
      </form>
    </PublicAuthShell>
  )
}
