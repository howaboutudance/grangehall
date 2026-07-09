// SPDX-License-Identifier: AGPL-3.0-only

// Admin settings: rotate the password (DESIGN §6.3 — rotation happens
// only here, never via the env var) and revoke-all-sessions.
import { ConnectError } from "@connectrpc/connect";
import { useState, type FormEvent } from "react";
import { useNavigate } from "react-router-dom";
import { useClient } from "../../api/transport";
import {
  ConfirmButton,
  ErrorBox,
  inputCls,
  labelCls,
  primaryBtnCls,
} from "../../components/ui";
import { AuthService } from "../../gen/events/v1/auth_pb";

export function SettingsPage() {
  const auth = useClient(AuthService);
  const navigate = useNavigate();
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [confirm, setConfirm] = useState("");
  const [error, setError] = useState<ConnectError | string>();
  const [done, setDone] = useState(false);
  const [busy, setBusy] = useState(false);

  async function changePassword(e: FormEvent) {
    e.preventDefault();
    setError(undefined);
    setDone(false);
    if (next !== confirm) {
      setError("New passwords don't match.");
      return;
    }
    setBusy(true);
    try {
      await auth.changePassword({ currentPassword: current, newPassword: next });
      setDone(true);
      setCurrent("");
      setNext("");
      setConfirm("");
    } catch (err) {
      setError(ConnectError.from(err));
    } finally {
      setBusy(false);
    }
  }

  async function revokeAll() {
    try {
      await auth.revokeAllSessions({});
    } finally {
      navigate("/admin/login");
    }
  }

  return (
    <div className="max-w-md">
      <h1 className="text-xl font-semibold">Settings</h1>

      <form onSubmit={changePassword} className="mt-6 space-y-4">
        <h2 className="text-base font-semibold">Change password</h2>
        <div>
          <label htmlFor="settings-current" className={labelCls}>
            Current password
          </label>
          <input
            id="settings-current"
            data-testid="settings-current"
            type="password"
            className={`mt-1 ${inputCls}`}
            value={current}
            onChange={(e) => setCurrent(e.target.value)}
            required
            autoComplete="current-password"
          />
        </div>
        <div>
          <label htmlFor="settings-new" className={labelCls}>
            New password
          </label>
          <input
            id="settings-new"
            data-testid="settings-new"
            type="password"
            className={`mt-1 ${inputCls}`}
            value={next}
            onChange={(e) => setNext(e.target.value)}
            required
            minLength={12}
            autoComplete="new-password"
          />
          <p className="mt-1 text-xs text-stone-500">At least 12 characters.</p>
        </div>
        <div>
          <label htmlFor="settings-confirm" className={labelCls}>
            Confirm new password
          </label>
          <input
            id="settings-confirm"
            data-testid="settings-confirm"
            type="password"
            className={`mt-1 ${inputCls}`}
            value={confirm}
            onChange={(e) => setConfirm(e.target.value)}
            required
            autoComplete="new-password"
          />
        </div>
        {error ? <ErrorBox error={error} title="Couldn't change password" /> : null}
        {done ? (
          <p
            className="text-sm font-medium text-emerald-700"
            data-testid="settings-password-changed"
          >
            Password changed ✓
          </p>
        ) : null}
        <button
          type="submit"
          data-testid="settings-change-password"
          className={primaryBtnCls}
          disabled={busy}
        >
          {busy ? "Changing…" : "Change password"}
        </button>
      </form>

      <section className="mt-10">
        <h2 className="text-base font-semibold">Sessions</h2>
        <p className="mt-1 text-sm text-stone-500">
          Signs out every session on every device — including this one. Use
          on suspected compromise.
        </p>
        <div className="mt-3">
          <ConfirmButton
            testId="settings-revoke-all"
            confirmLabel="Sign out everywhere?"
            onConfirm={() => void revokeAll()}
          >
            Revoke all sessions
          </ConfirmButton>
        </div>
      </section>
    </div>
  );
}
