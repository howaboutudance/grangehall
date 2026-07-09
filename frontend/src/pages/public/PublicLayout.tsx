// SPDX-License-Identifier: AGPL-3.0-only
import { Link, Outlet } from "react-router-dom";
import { ORG_NAME } from "../../lib/format";

export function PublicLayout() {
  return (
    <div className="min-h-screen bg-stone-50 text-stone-900">
      <header className="border-b border-stone-200 bg-white">
        <div className="mx-auto flex max-w-3xl items-baseline justify-between px-4 py-5">
          <Link
            to="/"
            className="text-xl font-semibold tracking-tight text-stone-900 hover:text-teal-800"
            data-testid="masthead"
          >
            {ORG_NAME}
          </Link>
          <nav className="flex items-center gap-4 text-sm">
            <Link to="/" className="text-stone-600 hover:text-teal-800">
              Events
            </Link>
            <a
              href="/calendar.ics"
              className="text-stone-600 hover:text-teal-800"
              title="Subscribe in your calendar app"
            >
              Subscribe 📅
            </a>
          </nav>
        </div>
      </header>
      <main className="mx-auto max-w-3xl px-4 py-8">
        <Outlet />
      </main>
      <footer className="mx-auto max-w-3xl px-4 pb-10 pt-4 text-xs text-stone-400">
        <p>
          Events are also available as a{" "}
          <a href="/calendar.ics" className="underline hover:text-teal-800">
            calendar subscription
          </a>
          .
        </p>
      </footer>
    </div>
  );
}
