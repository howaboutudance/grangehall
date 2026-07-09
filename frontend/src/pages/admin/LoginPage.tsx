// SPDX-License-Identifier: AGPL-3.0-only
import { ConnectError } from "@connectrpc/connect";
import { useState, type FormEvent } from "react";
import { useNavigate } from "react-router-dom";
import { useClient } from "../../api/transport";
import { ErrorBox, inputCls, labelCls, primaryBtnCls } from "../../components/ui";
import { AuthService } from "../../gen/events/v1/auth_pb";

export function LoginPage() {
  const auth = useClient(AuthService);
  const navigate = useNavigate();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<ConnectError>();
  const [busy, setBusy] = useState(false);

  async function onSubmit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await auth.login({ username, password });
      navigate("/admin");
    } catch (err) {
      setError(ConnectError.from(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="mx-auto mt-16 max-w-sm px-4">
      <h1 className="text-xl font-semibold">Admin login</h1>
      <form onSubmit={onSubmit} className="mt-6 space-y-4">
        <div>
          <label htmlFor="admin-login-username" className={labelCls}>
            Username
          </label>
          <input
            id="admin-login-username"
            data-testid="admin-login-username"
            className={`mt-1 ${inputCls}`}
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            required
            autoComplete="username"
          />
        </div>
        <div>
          <label htmlFor="admin-login-password" className={labelCls}>
            Password
          </label>
          <input
            id="admin-login-password"
            data-testid="admin-login-password"
            type="password"
            className={`mt-1 ${inputCls}`}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            required
            autoComplete="current-password"
          />
        </div>
        {error ? <ErrorBox error={error} title="Login failed" /> : null}
        <button
          type="submit"
          data-testid="admin-login-submit"
          className={primaryBtnCls}
          disabled={busy}
        >
          {busy ? "Signing in…" : "Sign in"}
        </button>
      </form>
    </div>
  );
}
