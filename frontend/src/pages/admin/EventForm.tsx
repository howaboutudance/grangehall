// SPDX-License-Identifier: AGPL-3.0-only

// Shared admin event form (create + edit). Plain forms are fine here;
// the public side is the face (IMPLEMENTATION_PLAN §4 B5).
import type { Timestamp } from "@bufbuild/protobuf/wkt";
import { useState, type FormEvent } from "react";
import { RecurrenceEditor } from "../../components/RecurrenceEditor";
import { inputCls, labelCls, primaryBtnCls } from "../../components/ui";
import type { Event, Recurrence } from "../../gen/events/v1/common_pb";
import {
  browserTimezone,
  localInputToTs,
  timezoneOptions,
  tsToLocalInput,
} from "../../lib/datetime";

export interface EventFormValues {
  title: string;
  description: string;
  timezone: string;
  start: Timestamp;
  end: Timestamp;
  locationName: string;
  locationAddress: string;
  recurrence?: Recurrence;
}

export function EventForm({
  initial,
  submitLabel,
  busy,
  onSubmit,
}: {
  initial?: Event;
  submitLabel: string;
  busy: boolean;
  onSubmit: (values: EventFormValues) => void;
}) {
  const [title, setTitle] = useState(initial?.title ?? "");
  const [description, setDescription] = useState(initial?.description ?? "");
  const [timezone, setTimezone] = useState(
    initial?.timezone || browserTimezone(),
  );
  const [start, setStart] = useState(tsToLocalInput(initial?.start));
  const [end, setEnd] = useState(tsToLocalInput(initial?.end));
  const [locationName, setLocationName] = useState(
    initial?.location?.name ?? "",
  );
  const [locationAddress, setLocationAddress] = useState(
    initial?.location?.address ?? "",
  );
  const [recurrence, setRecurrence] = useState<Recurrence | undefined>(
    initial?.recurrence,
  );
  const [problem, setProblem] = useState<string>();

  function submit(e: FormEvent) {
    e.preventDefault();
    setProblem(undefined);
    const startTs = localInputToTs(start);
    const endTs = localInputToTs(end);
    if (!startTs || !endTs) {
      setProblem("Start and end times are required.");
      return;
    }
    if (
      (endTs.seconds ?? 0n) < (startTs.seconds ?? 0n) ||
      ((endTs.seconds ?? 0n) === (startTs.seconds ?? 0n) &&
        (endTs.nanos ?? 0) < (startTs.nanos ?? 0))
    ) {
      setProblem("End must not precede start.");
      return;
    }
    onSubmit({
      title,
      description,
      timezone,
      start: startTs,
      end: endTs,
      locationName,
      locationAddress,
      recurrence,
    });
  }

  return (
    <form onSubmit={submit} className="max-w-xl space-y-4" data-testid="event-form">
      <div>
        <label htmlFor="event-title" className={labelCls}>
          Title
        </label>
        <input
          id="event-title"
          data-testid="event-title"
          className={`mt-1 ${inputCls}`}
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          required
          maxLength={200}
        />
      </div>
      <div>
        <label htmlFor="event-description" className={labelCls}>
          Description
        </label>
        <textarea
          id="event-description"
          data-testid="event-description"
          className={`mt-1 ${inputCls}`}
          rows={5}
          value={description}
          onChange={(e) => setDescription(e.target.value)}
        />
      </div>
      <div className="grid grid-cols-2 gap-3">
        <div>
          <label htmlFor="event-start" className={labelCls}>
            Starts
          </label>
          <input
            id="event-start"
            data-testid="event-start"
            type="datetime-local"
            className={`mt-1 ${inputCls}`}
            value={start}
            onChange={(e) => setStart(e.target.value)}
            required
          />
        </div>
        <div>
          <label htmlFor="event-end" className={labelCls}>
            Ends
          </label>
          <input
            id="event-end"
            data-testid="event-end"
            type="datetime-local"
            className={`mt-1 ${inputCls}`}
            value={end}
            onChange={(e) => setEnd(e.target.value)}
            required
          />
        </div>
      </div>
      <div>
        <label htmlFor="event-timezone" className={labelCls}>
          Time zone
        </label>
        <select
          id="event-timezone"
          data-testid="event-timezone"
          className={`mt-1 ${inputCls}`}
          value={timezone}
          onChange={(e) => setTimezone(e.target.value)}
        >
          {timezoneOptions().map((tz) => (
            <option key={tz} value={tz}>
              {tz}
            </option>
          ))}
        </select>
        <p className="mt-1 text-xs text-stone-500">
          Recurrence keeps this zone's wall-clock time across DST changes.
          Times above are entered in your browser's local time.
        </p>
      </div>
      <div className="grid grid-cols-2 gap-3">
        <div>
          <label htmlFor="event-location-name" className={labelCls}>
            Location name
          </label>
          <input
            id="event-location-name"
            data-testid="event-location-name"
            className={`mt-1 ${inputCls}`}
            value={locationName}
            onChange={(e) => setLocationName(e.target.value)}
          />
        </div>
        <div>
          <label htmlFor="event-location-address" className={labelCls}>
            Address
          </label>
          <input
            id="event-location-address"
            data-testid="event-location-address"
            className={`mt-1 ${inputCls}`}
            value={locationAddress}
            onChange={(e) => setLocationAddress(e.target.value)}
          />
        </div>
      </div>
      <RecurrenceEditor value={recurrence} onChange={setRecurrence} />
      {problem ? (
        <p className="text-sm font-medium text-red-700" role="alert">
          {problem}
        </p>
      ) : null}
      <button
        type="submit"
        data-testid="event-submit"
        className={primaryBtnCls}
        disabled={busy}
      >
        {busy ? "Saving…" : submitLabel}
      </button>
    </form>
  );
}
