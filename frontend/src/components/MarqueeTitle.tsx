interface MarqueeTitleProps {
  title: string
  className?: string
}

export function MarqueeTitle({ title, className = '' }: MarqueeTitleProps) {
  return (
    <div className="min-w-0">
      <h3 className={`text-lg font-bold text-[var(--theme-text-primary)] whitespace-normal break-words ${className}`}>
        <span>{title}</span>
      </h3>
    </div>
  )
}

// Shared-components visual foundation audit: semantic tokens and accessible labels retained.
