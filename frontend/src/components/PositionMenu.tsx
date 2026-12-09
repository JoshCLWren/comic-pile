import { useState, useEffect, useRef, useCallback } from 'react'
import type { ComponentType, SVGProps } from 'react'
import {
  ArrowDownIcon,
  ArrowUpIcon,
  ArrowUturnLeftIcon,
  ArrowsUpDownIcon,
  ClockIcon,
  LinkIcon,
  PencilSquareIcon,
  TrashIcon,
} from '@heroicons/react/24/outline'
import type { ThreadListItem } from '../types'
import { usePositionMenu } from '../contexts/usePositionMenu'
import OverlayPortal from './OverlayPortal'
import { SERIES_ACTIONS_TRIGGER_ATTRIBUTE } from './seriesActionsTrigger'
import { SNOOZE_REQUIRES_PENDING_SERIES_REASON } from './snoozeAvailability'

interface PositionMenuProps {
  thread: ThreadListItem
  onMoveToFront: (threadId: number) => void
  onReposition: (thread: ThreadListItem) => void
  onMoveToBack: (threadId: number) => void
  onEdit: (thread: ThreadListItem) => void
  onDependencies: (thread: ThreadListItem) => void
  // called when the user selects the Delete action from the menu
  onDelete: (threadId: number) => void
  // called when the user selects the Remove from Queue action
  onRemoveFromQueue?: (threadId: number) => void
  positionActionsAvailable?: boolean
  snoozeLabel?: string
  snoozeDisabled?: boolean
  /**
   * Why the snooze entry is disabled. Defaults to the shared pending-series
   * rule so a disabled control always explains itself (#3260).
   */
  snoozeDisabledReason?: string
  onSnooze?: (thread: ThreadListItem) => void
  sortBy?: 'position' | 'alphabetical' | 'created'
}

export default function PositionMenu({
  thread,
  onMoveToFront,
  onReposition,
  onMoveToBack,
  onEdit,
  onDependencies,
  onDelete,
  onRemoveFromQueue,
  snoozeLabel,
  snoozeDisabled,
  snoozeDisabledReason = SNOOZE_REQUIRES_PENDING_SERIES_REASON,
  onSnooze,
  positionActionsAvailable = true,
  sortBy = 'position',
}: PositionMenuProps) {
  const { openThreadId, closeMenu: closeContextMenu, openMenu, toggleMenu } = usePositionMenu()
  const isOpen = openThreadId === thread.id

  const triggerRef = useRef<HTMLButtonElement>(null)
  const triggerContainerRef = useRef<HTMLDivElement>(null)
  const menuRef = useRef<HTMLDivElement>(null)
  const menuItemsRef = useRef<(HTMLButtonElement | null)[]>([])
  const clickFromKeyboardRef = useRef(false)
  const [menuPosition, setMenuPosition] = useState<{ top: number; right: number } | null>(null)

  const updateMenuPosition = useCallback(() => {
    const trigger = triggerRef.current
    if (!trigger) return

    const rect = trigger.getBoundingClientRect()
    const menuWidth = menuRef.current?.getBoundingClientRect().width || 208
    const menuHeight = menuRef.current?.getBoundingClientRect().height || 300
    const horizontalPadding = 4
    const viewportWidth = document.documentElement.clientWidth
    const left = Math.min(
      Math.max(horizontalPadding, rect.right - menuWidth),
      Math.max(horizontalPadding, viewportWidth - menuWidth - horizontalPadding),
    )
    const belowTop = rect.bottom + 4
    const top = belowTop + menuHeight > window.innerHeight
      ? Math.max(horizontalPadding, rect.top - menuHeight - 4)
      : belowTop
    const nextPosition = {
      top,
      right: Math.max(horizontalPadding, viewportWidth - left - menuWidth),
    }
    setMenuPosition((currentPosition) => {
      if (
        currentPosition?.top === nextPosition.top &&
        currentPosition?.right === nextPosition.right
      ) {
        return currentPosition
      }
      return nextPosition
    })
  }, [])

  const closeMenu = useCallback(() => {
    closeContextMenu()
    // We use a timeout to ensure the menu has fully unmounted before attempting
    // to restore focus, which prevents the focus from being lost to the body.
    setTimeout(() => {
      triggerRef.current?.focus()
    }, 0)
  }, [closeContextMenu])

  useEffect(() => {
    if (!isOpen) return

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        closeContextMenu()
        return
      }

      if (e.key === 'ArrowDown') {
        e.preventDefault()
        const items = menuItemsRef.current
        // Helper to find first button (skip holes and nulls)
        const findFirstButton = () => {
          for (let i = 0; i < items.length; i++) {
            if (items[i]) return items[i]
          }
          return null
        }
        const firstButton = findFirstButton()

        if (document.activeElement === triggerRef.current) {
          firstButton?.focus()
        } else {
          // Find current index in sparse array
          let currentIndex = -1
          for (let i = 0; i < items.length; i++) {
            if (items[i] === document.activeElement) {
              currentIndex = i
              break
            }
          }
          if (currentIndex === -1) {
            firstButton?.focus()
            return
          }
          // Find next button
          let nextIndex = currentIndex + 1
          while (nextIndex < items.length && !items[nextIndex]) {
            nextIndex++
          }
          if (nextIndex < items.length) {
            items[nextIndex]?.focus()
          } else {
            // Wrap to first button
            firstButton?.focus()
          }
        }
      }

      if (e.key === 'ArrowUp') {
        e.preventDefault()
        const items = menuItemsRef.current.filter(Boolean)
        const currentIndex = items.findIndex((item) => item === document.activeElement)
        let prevItem = items[currentIndex - 1]
        if (prevItem) {
          prevItem.focus()
        } else {
          triggerRef.current?.focus()
        }
      }
    }

    document.addEventListener('keydown', handleKeyDown)
    return () => document.removeEventListener('keydown', handleKeyDown)
  }, [isOpen, closeContextMenu])

  useEffect(() => {
    if (!isOpen) return

    updateMenuPosition()
    const frame = requestAnimationFrame(updateMenuPosition)
    window.addEventListener('resize', updateMenuPosition)
    document.addEventListener('scroll', updateMenuPosition, true)

    return () => {
      cancelAnimationFrame(frame)
      window.removeEventListener('resize', updateMenuPosition)
      document.removeEventListener('scroll', updateMenuPosition, true)
    }
  }, [isOpen, updateMenuPosition])

  useEffect(() => {
    if (!isOpen) return

    const handleClickOutside = (e: MouseEvent) => {
      // SAFETY: click event targets are always DOM nodes, and Node.contains() requires a Node argument.
      const target = e.target as Node
      if (
        !menuRef.current?.contains(target) &&
        !triggerContainerRef.current?.contains(target)
      ) {
        closeMenu()
      }
    }

    document.addEventListener('mousedown', handleClickOutside)
    return () => document.removeEventListener('mousedown', handleClickOutside)
  }, [isOpen, closeMenu])

  const handleTriggerClick = (e: React.MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation()
    if (clickFromKeyboardRef.current) {
      clickFromKeyboardRef.current = false
      return
    }
    toggleMenu(thread.id)
  }

  // Tracks whether the menu was opened via keyboard (Enter/Space/ArrowDown)
  // so we can focus the first menu item after the menu renders.
  const openedFromKeyboardRef = useRef(false)

  // Focuses the first real menu button. `menuItemsRef.current` is a sparse
  // array: a non-position sort renders an explanation row at index 0 that has
  // no button ref, so a plain `[0]?.focus()` would leave focus on the trigger.
  const focusFirstMenuItem = useCallback(() => {
    const items = menuItemsRef.current
    for (let i = 0; i < items.length; i++) {
      const item = items[i]
      if (item) {
        item.focus()
        return
      }
    }
  }, [])

  const handleTriggerKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === 'Enter' || e.key === ' ' || e.key === 'ArrowDown') {
      e.preventDefault()
      e.stopPropagation()
      clickFromKeyboardRef.current = true
      const menuAlreadyOpen = isOpen
      openedFromKeyboardRef.current = true
      openMenu(thread.id)
      window.setTimeout(() => {
        clickFromKeyboardRef.current = false
      }, 100)

      if (menuAlreadyOpen) {
        // `openMenu` keeps the same thread id, so `isOpen` stays true and the
        // focus effect below never re-runs. Enter the menu directly instead of
        // trapping focus on the trigger (#4290 review).
        openedFromKeyboardRef.current = false
        window.setTimeout(focusFirstMenuItem, 0)
      }
    }
  }

  // Focus the first menu item after the menu opens from keyboard.
  // This runs after the menu has rendered (since it watches isOpen).
  useEffect(() => {
    if (!isOpen || !openedFromKeyboardRef.current) return

    openedFromKeyboardRef.current = false

    // Wait for the menu to render in the next tick, then focus first button.
    // setTimeout(0) works in both browser and jsdom test environment.
    window.setTimeout(focusFirstMenuItem, 0)
  }, [isOpen, focusFirstMenuItem])

  type MenuIcon = ComponentType<{ className?: string; 'aria-hidden'?: boolean }>

  const menuItems: Array<{
    label: string
    icon?: MenuIcon
    ariaLabel: string
    destructive?: boolean
    disabled?: boolean
    // Explains why a disabled entry cannot be used. A disabled button does not
    // dispatch pointer events reliably, so this is also the only place the
    // reason can reach the reader on hover (#3260).
    title?: string
    action: () => void
    // When true, renders as a non-interactive explanation row instead of a menuitem
    isExplanation?: boolean
  }> = [
    // Explanation note when position actions are available but not in position sort
    ...(positionActionsAvailable && sortBy !== 'position'
      ? [{
          label: 'These actions change the saved position order',
          ariaLabel: '',
          disabled: true,
          action: () => {},
          isExplanation: true,
        }]
      : []),
    ...(positionActionsAvailable
      ? [
          {
            label: 'Move to Front',
            icon: ArrowUpIcon,
            ariaLabel: 'Move to front',
            title: sortBy !== 'position' ? 'Moves to position 1 in position order' : undefined,
            action: () => {
              onMoveToFront(thread.id)
              // The action handler restores focus to this row's trigger once the
              // refetched list settles; the remount detaches the element closeMenu
              // would focus (#3147).
              closeMenu()
            },
          },
          {
            label: 'Reposition\u2026',
            icon: ArrowsUpDownIcon,
            ariaLabel: 'Reposition series',
            title: sortBy !== 'position' ? 'Changes position in position order' : undefined,
            action: () => {
              onReposition(thread)
              // The reposition modal should manage focus restoration.
              closeMenu()
            },
          },
          {
            label: 'Move to Back',
            icon: ArrowDownIcon,
            ariaLabel: 'Move to back',
            title: sortBy !== 'position' ? 'Moves to last position in position order' : undefined,
            action: () => {
              onMoveToBack(thread.id)
              // Same as Move to Front.
              closeMenu()
            },
          },
        ]
      : []),
    {
      label: 'Edit Series',
      icon: PencilSquareIcon,
      ariaLabel: 'Edit series',
      action: () => {
        onEdit(thread)
        // The edit modal should manage focus restoration.
        closeMenu()
      },
    },
    ...(onSnooze && snoozeLabel ? [{
      label: snoozeLabel,
      icon: ClockIcon,
      ariaLabel: snoozeLabel,
      disabled: snoozeDisabled,
      title: snoozeDisabled ? snoozeDisabledReason : undefined,
      action: () => {
        if (!snoozeDisabled && onSnooze) {
          onSnooze(thread)
          // Snooze resets the queue cache, so the action handler restores
          // focus to the refetched trigger (#3147).
          closeMenu()
        }
      },
    }] : []),
    {
      label: 'Dependencies',
      icon: LinkIcon,
      ariaLabel: 'Manage dependencies',
      action: () => {
        onDependencies(thread)
        // The dependencies modal should manage focus restoration.
        closeMenu()
      },
    },
    ...(onRemoveFromQueue ? [{
      label: 'Remove from Queue',
      icon: ArrowUturnLeftIcon,
      ariaLabel: 'Remove from queue',
      action: () => {
        onRemoveFromQueue(thread.id)
        closeMenu()
      },
    }] : []),
    {
      label: 'Delete Series',
      icon: TrashIcon,
      ariaLabel: 'Delete series',
      destructive: true,
      action: () => {
        onDelete(thread.id)
        // The delete dialog should manage focus restoration.
        closeMenu()
      },
    },
  ]

  return (
    <div className="relative" ref={triggerContainerRef}>
      <button
        ref={triggerRef}
        type="button"
        onClick={handleTriggerClick}
        onKeyDown={handleTriggerKeyDown}
        className="flex items-center justify-center w-11 h-11 text-[var(--theme-text-dim)] hover:text-[var(--theme-text-primary)] transition-colors text-lg rounded-lg hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        aria-label="Series actions"
        aria-haspopup="menu"
        aria-expanded={isOpen}
        {...{ [SERIES_ACTIONS_TRIGGER_ATTRIBUTE]: thread.id }}
      >
        &#x22EE;
      </button>
      {isOpen && menuPosition && (
        <OverlayPortal>
          <div
            ref={menuRef}
            className="fixed w-52 bg-[var(--theme-bg-panel)] border border-[var(--theme-border)] rounded-xl shadow-2xl z-[1000] py-1 overflow-hidden"
            style={menuPosition}
            role="menu"
            aria-label="Series actions"
          >
            {menuItems.map((item, index) => (
              item.isExplanation ? (
                <div
                  key={item.label}
                  className="px-4 py-3 text-left text-xs text-[var(--theme-text-dim)] border-b border-[var(--theme-border)]"
                  role="separator"
                  aria-label={item.label}
                >
                  {item.label}
                </div>
              ) : (
                <button
                  key={item.label}
                  ref={(el) => { menuItemsRef.current[index] = el }}
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation()
                    item.action()
                  }}
                  aria-label={item.ariaLabel}
                  disabled={item.disabled}
                  title={item.title}
                  className={`w-full px-4 py-3 text-left text-sm transition-colors flex items-center gap-3 focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[var(--theme-focus-ring)] ${
                    item.disabled
                      ? 'text-[var(--theme-text-muted)] cursor-not-allowed'
                      : item.destructive
                        ? 'text-[var(--theme-error)] hover:bg-[var(--theme-error)]/10 hover:text-[var(--theme-error)] focus-visible:bg-[var(--theme-error)]/10 focus-visible:text-[var(--theme-error)]'
                        : 'text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:bg-[var(--theme-bg-hover)] focus-visible:text-[var(--theme-text-primary)]'
                  }`}
                  role="menuitem"
                >
                  {item.icon ? (
                    <item.icon className="h-4 w-4 shrink-0" aria-hidden="true" />
                  ) : null}
                  <span className="font-medium">{item.label}</span>
                </button>
              )
            ))}
          </div>
        </OverlayPortal>
      )}
    </div>
  )
}
