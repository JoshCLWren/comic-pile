import { useEffect, useRef, useState } from 'react'

export function useCanvasSize(widthProp?: number, heightProp?: number) {
  const rootRef = useRef<HTMLDivElement>(null)
  const [measured, setMeasured] = useState<{ width: number; height: number } | null>(null)

  const hasExplicitSize = widthProp !== undefined && heightProp !== undefined

  useEffect(() => {
    if (hasExplicitSize) return undefined
    const element = rootRef.current
    if (!element || typeof ResizeObserver === 'undefined') return undefined
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0]
      if (!entry) return
      const { width, height } = entry.contentRect
      // display:none (for example the hidden rating view) reports 0x0.
      // Keep the last visible size so committed art does not rebuild on reveal.
      if (width === 0 && height === 0) return
      setMeasured((previous) => {
        if (
          previous &&
          Math.abs(previous.width - width) < 1 &&
          Math.abs(previous.height - height) < 1
        ) {
          return previous
        }
        return { width, height }
      })
    })
    observer.observe(element)
    return () => observer.disconnect()
  }, [hasExplicitSize])

  const width = hasExplicitSize ? widthProp : (measured?.width ?? 0)
  const height = hasExplicitSize ? heightProp : (measured?.height ?? 0)

  return { rootRef, width, height }
}
