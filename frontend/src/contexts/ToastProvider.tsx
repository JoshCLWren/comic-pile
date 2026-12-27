import {
  useState,
  useCallback,
  useEffect,
  useRef,
} from "react";
import type { ReactNode } from "react";
import { XMarkIcon } from "@heroicons/react/24/outline";
import { ToastContext } from "./ToastContext";

type ToastType = "info" | "success" | "warning" | "error";

type Toast = {
  id: string;
  message: string;
  type: ToastType;
  action?: {
    label: string;
    onClick: () => void;
  };
};

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const timeoutIdsRef = useRef<Set<ReturnType<typeof setTimeout>>>(new Set());

  const showToast = useCallback(
    (
      message: string,
      type: ToastType = "info",
      action?: { label: string; onClick: () => void },
    ) => {
      const id = `${Date.now()}-${Math.random().toString(36).substring(7)}`;
      const newToast: Toast = { id, message, type, action };

      setToasts((prev) => [...prev, newToast]);

      const timeoutId = setTimeout(() => {
        setToasts((prev) => prev.filter((t) => t.id !== id));
        timeoutIdsRef.current.delete(timeoutId);
      }, TOAST_DURATION);

      timeoutIdsRef.current.add(timeoutId);
      return id;
    },
    [],
  );

  const removeToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  useEffect(() => {
    const timeoutIds = timeoutIdsRef.current;
    return () => {
      timeoutIds.forEach((timeoutId) => clearTimeout(timeoutId));
      timeoutIds.clear();
    };
  }, []);

  return (
    <ToastContext.Provider value={{ toasts, showToast, removeToast }}>
      {children}
      {/* Phones show messages at the top so they never cover the fixed bottom
          navigation or a bottom-anchored primary action such as Roll's Read it;
          from md up they keep the bottom-right desktop placement. */}
      <div className="fixed left-3 right-3 top-[max(0.5rem,env(safe-area-inset-top))] z-50 flex flex-col items-stretch gap-2 pointer-events-none md:bottom-4 md:left-auto md:right-4 md:top-auto md:items-end">
        {toasts.map((toast) => (
          <div
            key={toast.id}
            data-testid="toast-notification"
            className={`pointer-events-auto px-4 py-3 rounded-lg shadow-lg border backdrop-blur-sm max-w-md animate-slide-in surface-glass
               ${
                 toast.type === "error"
                   ? "border-[var(--theme-danger)] text-[var(--theme-danger)]"
                   : toast.type === "success"
                     ? "border-[var(--theme-success)] text-[var(--theme-success)]"
                     : toast.type === "warning"
                       ? "border-[var(--theme-warning)] text-[var(--theme-warning)]"
                       : "border-[var(--theme-border)] text-[var(--theme-text-primary)]"
               }`}
            role="alert"
          >
            <div className="flex items-start gap-2">
              <span className="text-sm font-medium">{toast.message}</span>
              {toast.action && (
                <button
                  onClick={toast.action.onClick}
                  className="ml-auto text-sm opacity-70 hover:opacity-100 min-h-[44px] min-w-[44px] flex items-center justify-center"
                  aria-label={toast.action.label}
                >
                  {toast.action.label}
                </button>
              )}
              <button
                onClick={() => removeToast(toast.id)}
                className="ml-auto text-sm opacity-70 hover:opacity-100 min-h-[44px] min-w-[44px] flex items-center justify-center"
                aria-label="Close notification"
              >
                <XMarkIcon className="h-4 w-4" aria-hidden="true" />
              </button>
            </div>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

const TOAST_DURATION = 5000;
