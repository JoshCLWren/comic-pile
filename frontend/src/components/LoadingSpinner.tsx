type LoadingSpinnerSize = 'sm' | 'md' | 'lg'

interface LoadingSpinnerProps {
  message?: string
  fullScreen?: boolean
  size?: LoadingSpinnerSize
}

export default function LoadingSpinner({
  message = 'Loading...',
  fullScreen = false,
  size = 'md',
}: LoadingSpinnerProps) {
  const sizeClasses: Record<LoadingSpinnerSize, string> = {
    sm: 'w-4 h-4 border-2',
    md: 'w-6 h-6 border-2',
    lg: 'w-8 h-8 border-3',
  }

  const spinnerClass = sizeClasses[size]

  const content = (
    <div
      className="flex flex-col items-center justify-center gap-3"
      role="status"
      aria-live="polite"
      aria-label={message ? undefined : 'Loading'}
    >
      <div
        className={`${spinnerClass} border-[var(--theme-border)] border-t-[var(--theme-comic-accent)] rounded-full animate-spin motion-reduce:animate-none`}
        aria-hidden="true"
      />
      {message && <span className="text-sm text-[var(--theme-text-muted)]">{message}</span>}
    </div>
  )

  if (fullScreen) {
    return <div className="flex items-center justify-center h-screen">{content}</div>
  }

  return content
}
