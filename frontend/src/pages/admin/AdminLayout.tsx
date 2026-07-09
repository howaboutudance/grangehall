// SPDX-License-Identifier: AGPL-3.0-only

// Admin shell: gates children on GetSession, redirects to login when
// unauthenticated.
import { Link, Outlet, useLocation, useNavigate } from "react-router-dom";
import { useClient } from "../../api/transport";
import { useQuery } from "../../api/useQuery";
import { Spinner } from "../../components/ui";
import { AuthService } from "../../gen/events/v1/auth_pb";
import { Navigate } from "react-router-dom";

export function AdminLayout() {
  const auth = useClient(AuthService);
  const navigate = useNavigate();
  const location = useLocation();
  const session = useQuery(() => auth.getSession({}), [location.pathname]);

  if (session.loading) return <Spinner label="Checking session…" />;
  if (session.error || !session.data?.authenticated) {
    return <Navigate to="/admin/login" replace />;
  }

  async function logout() {
    await auth.logout({});
    navigate("/admin/login");
  }

  return (
    <div className="min-h-screen bg-white text-stone-900">
      <header className="border-b border-stone-200 bg-stone-100">
        <div className="mx-auto flex max-w-5xl items-center justify-between px-4 py-3">
          <nav className="flex items-center gap-4 text-sm font-medium">
            <span className="text-stone-500">Admin</span>
            <Link to="/admin" className="hover:text-teal-800">
              Events
            </Link>
            <Link to="/admin/sources" className="hover:text-teal-800">
              Sources
            </Link>
            <Link to="/admin/settings" className="hover:text-teal-800">
              Settings
            </Link>
            <Link to="/" className="text-stone-500 hover:text-teal-800">
              View site ↗
            </Link>
          </nav>
          <button
            type="button"
            data-testid="admin-logout"
            onClick={() => void logout()}
            className="text-sm text-stone-600 underline hover:text-stone-900"
          >
            Log out ({session.data.username})
          </button>
        </div>
      </header>
      <main className="mx-auto max-w-5xl px-4 py-6">
        <Outlet />
      </main>
    </div>
  );
}
