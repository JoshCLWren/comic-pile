import { useRef } from 'react'

/**
 * Return the same array instance while every item is the same object.
 *
 * A caller that rebuilds an array on each render (a projection of query data,
 * for example) can hand it here and keep memo identity downstream without
 * deep-comparing its contents.
 */
export function useSameItems<T>(items: T[]): T[] {
  const ref = useRef(items)
  const previous = ref.current
  if (previous.length !== items.length || previous.some((item, index) => item !== items[index])) {
    ref.current = items
  }
  return ref.current
}