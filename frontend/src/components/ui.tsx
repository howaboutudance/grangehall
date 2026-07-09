// SPDX-License-Identifier: AGPL-3.0-only

// Small shared UI primitives.
import type { ConnectError } from "@connectrpc/connect";
import { useState, type ReactNode } from "react";

export function Spinner({ label = "Loading…" }: { label?: string }) {
  return (
    <div className="flex items-center gap-3 py-10 text-stone-500" role="status">
      <span className="h-4 w-4 animate-spin rounded-full border-2 border-stone-300 border-t-teal-600" />
      {label}
    </div>
  );
}

export function ErrorBox({
  error,
  title = "Something went wrong",
}: {
  error?: ConnectError | string;
  title?: string;
}) {
  return (
    <div
      className="rounded-lg border border-red-200 bg-red-50 p-4 text-red-800"
      role="alert"
      data-testid="error-box"
    >
      <p className="font-medium">{title}</p>
      {error ? (
        <p className="mt-1 text-sm">
          {typeof error === "string" ? error : error.rawMessage}
        </p>
      ) : null}
    </div>
  );
}

export function EmptyState({ children }: { children: ReactNode }) {
  return (
    <div className="rounded-lg border border-dashed border-stone-300 p-10 text-center text-stone-500">
      {children}
    </div>
  );
}

export function Badge({
  children,
  tone = "neutral",
}: {
  children: ReactNode;
  tone?: "neutral" | "green" | "amber" | "red";
}) {
  const tones = {
    neutral: "bg-stone-100 text-stone-700",
    green: "bg-emerald-100 text-emerald-800",
    amber: "bg-amber-100 text-amber-800",
    red: "bg-red-100 text-red-800",
  } as const;
  return (
    <span
      className={`inline-block rounded-full px-2 py-0.5 text-xs font-medium ${tones[tone]}`}
    >
      {children}
    </span>
  );
}

/** A button whose destructive action requires a second click to confirm. */
export function ConfirmButton({
  children,
  confirmLabel = "Really?",
  onConfirm,
  className = "",
  testId,
}: {
  children: ReactNode;
  confirmLabel?: string;
  onConfirm: () => void;
  className?: string;
  testId?: string;
}) {
  const [armed, setArmed] = useState(false);
  return (
    <button
      type="button"
      data-testid={testId}
      className={
        className ||
        (armed
          ? "rounded bg-red-600 px-3 py-1.5 text-sm font-medium text-white"
          : "rounded border border-red-300 px-3 py-1.5 text-sm font-medium text-red-700 hover:bg-red-50")
      }
      onClick={() => {
        if (armed) {
          setArmed(false);
          onConfirm();
        } else {
          setArmed(true);
          setTimeout(() => setArmed(false), 4000);
        }
      }}
    >
      {armed ? confirmLabel : children}
    </button>
  );
}

export const inputCls =
  "w-full rounded-md border border-stone-300 px-3 py-2 text-stone-900 shadow-sm focus:border-teal-600 focus:outline-none focus:ring-1 focus:ring-teal-600";
export const labelCls = "block text-sm font-medium text-stone-700";
export const primaryBtnCls =
  "inline-flex items-center justify-center rounded-md bg-teal-700 px-4 py-2 font-medium text-white shadow-sm hover:bg-teal-800 focus:outline-none focus:ring-2 focus:ring-teal-600 focus:ring-offset-1 disabled:opacity-50";
export const secondaryBtnCls =
  "inline-flex items-center justify-center rounded-md border border-stone-300 bg-white px-3 py-1.5 text-sm font-medium text-stone-700 shadow-sm hover:bg-stone-50";
