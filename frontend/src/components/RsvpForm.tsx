// SPDX-License-Identifier: AGPL-3.0-only

// Public RSVP form. Email is required (the confirmation + self-edit link
// travel by email, PRD §6.5); notification opt-ins default UNchecked —
// affirmative consent only (PRD §6.7). Submission yields a PENDING RSVP
// that does not count until confirmed via the emailed link.
import { ConnectError } from "@connectrpc/connect";
import { useState, type FormEvent } from "react";
import { useClient } from "../api/transport";
import { RsvpStatus } from "../gen/events/v1/common_pb";
import { RsvpService } from "../gen/events/v1/rsvp_pb";
import { ErrorBox, inputCls, labelCls, primaryBtnCls } from "./ui";

export function RsvpForm({ instanceId }: { instanceId: string }) {
  const rsvps = useClient(RsvpService);
  const [alias, setAlias] = useState("");
  const [email, setEmail] = useState("");
  const [phone, setPhone] = useState("");
  const [status, setStatus] = useState<RsvpStatus>(RsvpStatus.GOING);
  const [optInEmail, setOptInEmail] = useState(false);
  const [optInSms, setOptInSms] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<ConnectError>();
  const [pending, setPending] = useState(false);

  async function onSubmit(e: FormEvent) {
    e.preventDefault();
    setSubmitting(true);
    setError(undefined);
    try {
      await rsvps.createRsvp({
        instanceId,
        alias,
        email,
        phone: phone || undefined,
        status,
        emailNotificationsOptIn: optInEmail,
        smsNotificationsOptIn: optInSms,
      });
      setPending(true);
    } catch (err) {
      setError(ConnectError.from(err));
    } finally {
      setSubmitting(false);
    }
  }

  if (pending) {
    return (
      <div
        className="mt-4 rounded-xl border border-teal-200 bg-teal-50 p-5"
        data-testid="rsvp-pending-notice"
      >
        <p className="font-semibold text-teal-900">
          Almost there — check your email ✉️
        </p>
        <p className="mt-1 text-sm text-teal-800">
          We sent a confirmation link to <strong>{email}</strong>. Your RSVP
          doesn't count until you click it. The email also contains a link to
          change or cancel your RSVP later.
        </p>
      </div>
    );
  }

  return (
    <form onSubmit={onSubmit} className="mt-4 max-w-md space-y-4" noValidate={false}>
      <div>
        <label htmlFor="rsvp-alias" className={labelCls}>
          Display name
        </label>
        <input
          id="rsvp-alias"
          data-testid="rsvp-alias"
          className={`mt-1 ${inputCls}`}
          value={alias}
          onChange={(e) => setAlias(e.target.value)}
          required
          maxLength={100}
          placeholder="How you'll appear on this page"
        />
        <p className="mt-1 text-xs text-stone-500">
          Shown publicly on this page. It doesn't have to be your real name.
        </p>
      </div>
      <div>
        <label htmlFor="rsvp-email" className={labelCls}>
          Email <span className="text-red-600">*</span>
        </label>
        <input
          id="rsvp-email"
          data-testid="rsvp-email"
          type="email"
          className={`mt-1 ${inputCls}`}
          value={email}
          onChange={(e) => setEmail(e.target.value)}
          required
          placeholder="you@example.com"
        />
        <p className="mt-1 text-xs text-stone-500">
          Required — we email you a confirmation and a link to edit your RSVP.
          Never shown publicly.
        </p>
      </div>
      <div>
        <label htmlFor="rsvp-phone" className={labelCls}>
          Phone <span className="text-stone-400">(optional)</span>
        </label>
        <input
          id="rsvp-phone"
          data-testid="rsvp-phone"
          type="tel"
          className={`mt-1 ${inputCls}`}
          value={phone}
          onChange={(e) => setPhone(e.target.value)}
          placeholder="+1 555 555 5555"
        />
      </div>
      <div>
        <label htmlFor="rsvp-status" className={labelCls}>
          Your answer
        </label>
        <select
          id="rsvp-status"
          data-testid="rsvp-status"
          className={`mt-1 ${inputCls}`}
          value={status}
          onChange={(e) => setStatus(Number(e.target.value) as RsvpStatus)}
        >
          <option value={RsvpStatus.GOING}>Going</option>
          <option value={RsvpStatus.MAYBE}>Maybe</option>
          <option value={RsvpStatus.NOT_GOING}>Not going</option>
          <option value={RsvpStatus.WAITLISTED}>Join waitlist</option>
        </select>
      </div>
      <fieldset className="space-y-2">
        <legend className="text-sm font-medium text-stone-700">
          Event updates <span className="text-stone-400">(opt-in)</span>
        </legend>
        <label className="flex items-start gap-2 text-sm text-stone-700">
          <input
            type="checkbox"
            data-testid="rsvp-optin-email"
            className="mt-0.5"
            checked={optInEmail}
            onChange={(e) => setOptInEmail(e.target.checked)}
          />
          Email me if this event changes or is cancelled
        </label>
        <label className="flex items-start gap-2 text-sm text-stone-700">
          <input
            type="checkbox"
            data-testid="rsvp-optin-sms"
            className="mt-0.5"
            checked={optInSms}
            onChange={(e) => setOptInSms(e.target.checked)}
          />
          Text me if this event changes or is cancelled
        </label>
      </fieldset>
      {error ? <ErrorBox error={error} title="RSVP failed" /> : null}
      <button
        type="submit"
        data-testid="rsvp-submit"
        className={primaryBtnCls}
        disabled={submitting}
      >
        {submitting ? "Sending…" : "RSVP"}
      </button>
    </form>
  );
}
