// SPDX-License-Identifier: AGPL-3.0-only

// /rsvp/manage?token=… — self-service RSVP editing. Tokens are
// single-use: every mutation returns a fresh edit token, which replaces
// the one in the URL. URL shape is a contract with server emails.
import { ConnectError } from "@connectrpc/connect";
import { useEffect, useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { useClient } from "../../api/transport";
import {
  ConfirmButton,
  ErrorBox,
  Spinner,
  inputCls,
  labelCls,
  primaryBtnCls,
} from "../../components/ui";
import { RsvpStatus } from "../../gen/events/v1/common_pb";
import { RsvpService, type SelfRsvp } from "../../gen/events/v1/rsvp_pb";
import { fmtDateTime } from "../../lib/format";

export function RsvpManagePage() {
  const [params, setParams] = useSearchParams();
  const urlToken = params.get("token") ?? "";
  const rsvps = useClient(RsvpService);

  // The live token: starts from the URL, replaced after each mutation.
  const [token, setToken] = useState(urlToken);
  const [rsvp, setRsvp] = useState<SelfRsvp>();
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<ConnectError>();
  const [cancelled, setCancelled] = useState(false);

  const [alias, setAlias] = useState("");
  const [phone, setPhone] = useState("");
  const [status, setStatus] = useState<RsvpStatus>(RsvpStatus.GOING);
  const [optInEmail, setOptInEmail] = useState(false);
  const [optInSms, setOptInSms] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);

  useEffect(() => {
    let live = true;
    setLoading(true);
    rsvps
      .getSelfRsvp({ token: urlToken })
      .then((res) => {
        if (!live || !res.rsvp) return;
        setRsvp(res.rsvp);
        setAlias(res.rsvp.alias);
        setPhone(res.rsvp.phone ?? "");
        setStatus(res.rsvp.status);
        setOptInEmail(res.rsvp.emailNotificationsOptIn);
        setOptInSms(res.rsvp.smsNotificationsOptIn);
      })
      .catch((e: unknown) => {
        if (live) setError(ConnectError.from(e));
      })
      .finally(() => {
        if (live) setLoading(false);
      });
    return () => {
      live = false;
    };
  }, [urlToken]);

  function adoptFreshToken(fresh: string) {
    setToken(fresh);
    setParams({ token: fresh }, { replace: true });
  }

  async function onSave(e: FormEvent) {
    e.preventDefault();
    setSaving(true);
    setError(undefined);
    setSaved(false);
    try {
      const res = await rsvps.updateSelfRsvp({
        token,
        alias,
        status,
        phone,
        emailNotificationsOptIn: optInEmail,
        smsNotificationsOptIn: optInSms,
      });
      if (res.rsvp) setRsvp(res.rsvp);
      adoptFreshToken(res.editToken);
      setSaved(true);
    } catch (err) {
      setError(ConnectError.from(err));
    } finally {
      setSaving(false);
    }
  }

  async function onCancel() {
    setError(undefined);
    try {
      await rsvps.cancelSelfRsvp({ token });
      setCancelled(true);
    } catch (err) {
      setError(ConnectError.from(err));
    }
  }

  if (!urlToken)
    return (
      <ErrorBox
        title="Missing link token"
        error="Use the manage link from your email."
      />
    );
  if (loading) return <Spinner label="Loading your RSVP…" />;
  if (cancelled) {
    return (
      <div
        className="rounded-xl border border-stone-200 bg-white p-6"
        data-testid="rsvp-cancelled-notice"
      >
        <h1 className="text-xl font-semibold">Your RSVP is cancelled</h1>
        <p className="mt-2 text-stone-600">
          Changed your mind? You can always RSVP again from the event page.
        </p>
        <p className="mt-4 text-sm">
          <Link to="/" className="text-teal-700 underline">
            ← Back to events
          </Link>
        </p>
      </div>
    );
  }
  if (error && !rsvp) {
    return (
      <ErrorBox
        title="This link didn't work"
        error="It may have expired or already been used. Check your most recent email from us for the latest link."
      />
    );
  }
  if (!rsvp) return <ErrorBox title="RSVP not found" />;

  return (
    <div className="max-w-md">
      <h1 className="text-2xl font-bold tracking-tight">Your RSVP</h1>
      <p className="mt-1 text-stone-600">
        {rsvp.eventTitle}
        {rsvp.instanceStart ? <> · {fmtDateTime(rsvp.instanceStart)}</> : null}
      </p>

      <form onSubmit={onSave} className="mt-6 space-y-4">
        <div>
          <label htmlFor="manage-alias" className={labelCls}>
            Display name
          </label>
          <input
            id="manage-alias"
            data-testid="manage-alias"
            className={`mt-1 ${inputCls}`}
            value={alias}
            onChange={(e) => setAlias(e.target.value)}
            required
            maxLength={100}
          />
        </div>
        <div>
          <label htmlFor="manage-status" className={labelCls}>
            Your answer
          </label>
          <select
            id="manage-status"
            data-testid="manage-status"
            className={`mt-1 ${inputCls}`}
            value={status}
            onChange={(e) => setStatus(Number(e.target.value) as RsvpStatus)}
          >
            <option value={RsvpStatus.GOING}>Going</option>
            <option value={RsvpStatus.MAYBE}>Maybe</option>
            <option value={RsvpStatus.NOT_GOING}>Not going</option>
            <option value={RsvpStatus.WAITLISTED}>Waitlist</option>
          </select>
        </div>
        <div>
          <label htmlFor="manage-phone" className={labelCls}>
            Phone <span className="text-stone-400">(optional)</span>
          </label>
          <input
            id="manage-phone"
            data-testid="manage-phone"
            type="tel"
            className={`mt-1 ${inputCls}`}
            value={phone}
            onChange={(e) => setPhone(e.target.value)}
          />
        </div>
        <fieldset className="space-y-2">
          <legend className="text-sm font-medium text-stone-700">
            Event updates
          </legend>
          <label className="flex items-start gap-2 text-sm text-stone-700">
            <input
              type="checkbox"
              data-testid="manage-optin-email"
              className="mt-0.5"
              checked={optInEmail}
              onChange={(e) => setOptInEmail(e.target.checked)}
            />
            Email me about changes
          </label>
          <label className="flex items-start gap-2 text-sm text-stone-700">
            <input
              type="checkbox"
              data-testid="manage-optin-sms"
              className="mt-0.5"
              checked={optInSms}
              onChange={(e) => setOptInSms(e.target.checked)}
            />
            Text me about changes
          </label>
        </fieldset>
        {error ? <ErrorBox error={error} title="Couldn't save" /> : null}
        {saved ? (
          <p className="text-sm font-medium text-emerald-700" data-testid="manage-saved">
            Saved ✓
          </p>
        ) : null}
        <div className="flex items-center gap-3">
          <button
            type="submit"
            data-testid="manage-save"
            className={primaryBtnCls}
            disabled={saving}
          >
            {saving ? "Saving…" : "Save changes"}
          </button>
          <ConfirmButton
            onConfirm={() => void onCancel()}
            confirmLabel="Yes, cancel my RSVP"
            testId="manage-cancel-rsvp"
          >
            Cancel RSVP
          </ConfirmButton>
        </div>
      </form>
    </div>
  );
}
