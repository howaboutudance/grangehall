// SPDX-License-Identifier: AGPL-3.0-only

// /rsvp/confirm?token=… — URL shape is a contract with the server's
// confirmation emails. Confirms on load; success hands off a fresh
// edit token to /rsvp/manage.
import { Link, useSearchParams } from "react-router-dom";
import { useClient } from "../../api/transport";
import { useQuery } from "../../api/useQuery";
import { ErrorBox, Spinner } from "../../components/ui";
import { RsvpService } from "../../gen/events/v1/rsvp_pb";
import { fmtDateTime } from "../../lib/format";

export function RsvpConfirmPage() {
  const [params] = useSearchParams();
  const token = params.get("token") ?? "";
  const rsvps = useClient(RsvpService);

  const q = useQuery(() => rsvps.confirmRsvp({ token }), [token]);

  if (!token)
    return <ErrorBox title="Missing confirmation token" error="This link is incomplete — use the link from your email." />;
  if (q.loading) return <Spinner label="Confirming your RSVP…" />;
  if (q.error || !q.data?.rsvp) {
    return (
      <div data-testid="confirm-error">
        <ErrorBox
          title="This confirmation link didn't work"
          error="It may have expired or already been used. If you already confirmed, you're all set — otherwise, RSVP again to get a fresh link."
        />
        <p className="mt-4 text-sm">
          <Link to="/" className="text-teal-700 underline">
            ← Back to events
          </Link>
        </p>
      </div>
    );
  }

  const { rsvp } = q.data;
  return (
    <div
      className="rounded-xl border border-emerald-200 bg-emerald-50 p-6"
      data-testid="confirm-success"
    >
      <h1 className="text-xl font-semibold text-emerald-900">
        You're confirmed 🎉
      </h1>
      <p className="mt-2 text-emerald-900">
        <strong>{rsvp.alias}</strong>, your RSVP for{" "}
        <strong>{rsvp.eventTitle}</strong>
        {rsvp.instanceStart ? <> on {fmtDateTime(rsvp.instanceStart)}</> : null}{" "}
        is in.
      </p>
      <p className="mt-4">
        <Link
          to={`/rsvp/manage?token=${encodeURIComponent(q.data.editToken)}`}
          className="font-medium text-teal-800 underline"
          data-testid="confirm-manage-link"
        >
          Change or cancel your RSVP
        </Link>
      </p>
    </div>
  );
}
