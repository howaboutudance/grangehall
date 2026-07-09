// SPDX-License-Identifier: AGPL-3.0-only

// Admin recurrence editor: none / simple composer / raw RRULE, plus an
// exdates list. Composes a domain Recurrence value.
import { create } from "@bufbuild/protobuf";
import type { Timestamp } from "@bufbuild/protobuf/wkt";
import { useState } from "react";
import {
  RecurrenceSchema,
  type Recurrence,
} from "../gen/events/v1/common_pb";
import { localInputToTs, tsToLocalInput } from "../lib/datetime";
import {
  composeRrule,
  tryParseSimple,
  type SimpleRecurrence,
} from "../lib/rrule";
import { inputCls, labelCls, secondaryBtnCls } from "./ui";

const DAYS: Array<[string, string]> = [
  ["MO", "Mon"],
  ["TU", "Tue"],
  ["WE", "Wed"],
  ["TH", "Thu"],
  ["FR", "Fri"],
  ["SA", "Sat"],
  ["SU", "Sun"],
];

type Mode = "none" | "simple" | "raw";

export function RecurrenceEditor({
  value,
  onChange,
}: {
  value?: Recurrence;
  onChange: (r: Recurrence | undefined) => void;
}) {
  const initialSimple = value ? tryParseSimple(value.rrule) : undefined;
  const [mode, setMode] = useState<Mode>(
    !value ? "none" : initialSimple ? "simple" : "raw",
  );
  const [simple, setSimple] = useState<SimpleRecurrence>(
    initialSimple ?? {
      freq: "WEEKLY",
      interval: 1,
      byday: [],
      ends: { type: "never" },
    },
  );
  const [raw, setRaw] = useState(value?.rrule ?? "");
  const [exdates, setExdates] = useState<Timestamp[]>(value?.exdates ?? []);

  function emit(m: Mode, s: SimpleRecurrence, r: string, ex: Timestamp[]) {
    if (m === "none") {
      onChange(undefined);
      return;
    }
    const rrule = m === "simple" ? composeRrule(s) : r;
    onChange(create(RecurrenceSchema, { rrule, exdates: ex, rdates: [] }));
  }

  return (
    <fieldset className="rounded border border-stone-200 p-3">
      <legend className="px-1 text-sm font-medium text-stone-700">
        Recurrence
      </legend>
      <select
        data-testid="recurrence-mode"
        className={inputCls}
        value={mode}
        onChange={(e) => {
          const m = e.target.value as Mode;
          setMode(m);
          emit(m, simple, raw, exdates);
        }}
      >
        <option value="none">Does not repeat</option>
        <option value="simple">Repeats…</option>
        <option value="raw">Raw RRULE</option>
      </select>

      {mode === "simple" ? (
        <div className="mt-3 space-y-3">
          <div className="flex gap-2">
            <label className="flex items-center gap-1 text-sm">
              Every
              <input
                type="number"
                min={1}
                className={`${inputCls} w-16`}
                value={simple.interval}
                onChange={(e) => {
                  const s = { ...simple, interval: Number(e.target.value) || 1 };
                  setSimple(s);
                  emit(mode, s, raw, exdates);
                }}
              />
            </label>
            <select
              data-testid="recurrence-freq"
              className={inputCls}
              value={simple.freq}
              onChange={(e) => {
                const s = {
                  ...simple,
                  freq: e.target.value as SimpleRecurrence["freq"],
                };
                setSimple(s);
                emit(mode, s, raw, exdates);
              }}
            >
              <option value="DAILY">day(s)</option>
              <option value="WEEKLY">week(s)</option>
              <option value="MONTHLY">month(s)</option>
            </select>
          </div>
          {simple.freq === "WEEKLY" ? (
            <div className="flex flex-wrap gap-2">
              {DAYS.map(([code, label]) => (
                <label key={code} className="flex items-center gap-1 text-sm">
                  <input
                    type="checkbox"
                    data-testid={`recurrence-byday-${code}`}
                    checked={simple.byday.includes(code)}
                    onChange={(e) => {
                      const byday = e.target.checked
                        ? [...simple.byday, code]
                        : simple.byday.filter((d) => d !== code);
                      const s = { ...simple, byday };
                      setSimple(s);
                      emit(mode, s, raw, exdates);
                    }}
                  />
                  {label}
                </label>
              ))}
            </div>
          ) : null}
          <div className="flex flex-wrap items-center gap-2 text-sm">
            Ends:
            <select
              data-testid="recurrence-ends"
              className={inputCls}
              value={simple.ends.type}
              onChange={(e) => {
                const t = e.target.value;
                const ends: SimpleRecurrence["ends"] =
                  t === "count"
                    ? { type: "count", n: 10 }
                    : t === "until"
                      ? { type: "until", date: "" }
                      : { type: "never" };
                const s = { ...simple, ends };
                setSimple(s);
                emit(mode, s, raw, exdates);
              }}
            >
              <option value="never">never</option>
              <option value="count">after N times</option>
              <option value="until">on a date</option>
            </select>
            {simple.ends.type === "count" ? (
              <input
                type="number"
                min={1}
                className={`${inputCls} w-20`}
                value={simple.ends.n}
                onChange={(e) => {
                  const s = {
                    ...simple,
                    ends: {
                      type: "count" as const,
                      n: Number(e.target.value) || 1,
                    },
                  };
                  setSimple(s);
                  emit(mode, s, raw, exdates);
                }}
              />
            ) : null}
            {simple.ends.type === "until" ? (
              <input
                type="date"
                className={inputCls}
                value={simple.ends.date}
                onChange={(e) => {
                  const s = {
                    ...simple,
                    ends: { type: "until" as const, date: e.target.value },
                  };
                  setSimple(s);
                  emit(mode, s, raw, exdates);
                }}
              />
            ) : null}
          </div>
        </div>
      ) : null}

      {mode === "raw" ? (
        <div className="mt-3">
          <label htmlFor="recurrence-raw" className={labelCls}>
            RRULE (RFC 5545)
          </label>
          <input
            id="recurrence-raw"
            data-testid="recurrence-raw"
            className={`mt-1 ${inputCls} font-mono text-sm`}
            value={raw}
            placeholder="FREQ=WEEKLY;BYDAY=TU"
            onChange={(e) => {
              setRaw(e.target.value);
              emit(mode, simple, e.target.value, exdates);
            }}
          />
        </div>
      ) : null}

      {mode !== "none" ? (
        <div className="mt-3">
          <p className={labelCls}>Excluded dates (EXDATE)</p>
          <ul className="mt-1 space-y-1">
            {exdates.map((ex, i) => (
              <li key={i} className="flex items-center gap-2">
                <input
                  type="datetime-local"
                  className={inputCls}
                  value={tsToLocalInput(ex)}
                  onChange={(e) => {
                    const ts = localInputToTs(e.target.value);
                    if (!ts) return;
                    const next = exdates.map((x, j) => (j === i ? ts : x));
                    setExdates(next);
                    emit(mode, simple, raw, next);
                  }}
                />
                <button
                  type="button"
                  className={secondaryBtnCls}
                  onClick={() => {
                    const next = exdates.filter((_, j) => j !== i);
                    setExdates(next);
                    emit(mode, simple, raw, next);
                  }}
                >
                  Remove
                </button>
              </li>
            ))}
          </ul>
          <button
            type="button"
            data-testid="recurrence-add-exdate"
            className={`mt-2 ${secondaryBtnCls}`}
            onClick={() => {
              const now = localInputToTs(
                new Date().toISOString().slice(0, 16),
              );
              if (!now) return;
              const next = [...exdates, now];
              setExdates(next);
              emit(mode, simple, raw, next);
            }}
          >
            Add excluded date
          </button>
        </div>
      ) : null}
    </fieldset>
  );
}
