// SPDX-License-Identifier: AGPL-3.0-only

//! Inbound direction: `.ics` text → [`ParsedEvent`]s.

use std::str::FromStr;

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use icalendar::{
    Calendar, CalendarComponent, Component, DatePerhapsTime, Event as IcalEvent, EventLike,
};

use crate::IcalError;

/// One VEVENT, mapped onto `domain::Event` fields (DESIGN §1: the modeled
/// superset), with the raw component text retained losslessly.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedEvent {
    pub uid: String,
    /// iCalendar SEQUENCE; 0 when absent.
    pub sequence: i32,
    /// SUMMARY.
    pub title: String,
    pub description: String,
    /// IANA zone name inferred from DTSTART's TZID; `UTC` for UTC,
    /// floating, unknown-TZID, and all-day values (see crate docs).
    pub timezone: String,
    pub dtstart: DateTime<Utc>,
    /// Exclusive end. Derived from DTEND, else DURATION, else the RFC 5545
    /// defaults (one day for all-day events, zero-length otherwise).
    pub dtend: DateTime<Utc>,
    pub all_day: bool,
    pub recurrence: Option<domain::Recurrence>,
    pub status: domain::EventStatus,
    /// LOCATION.
    pub location_name: String,
    /// Set when this component is a recurrence override (RECURRENCE-ID):
    /// the occurrence instant it overrides. `None` for series masters and
    /// non-recurring events.
    pub recurrence_id: Option<DateTime<Utc>>,
    /// The raw `BEGIN:VEVENT..END:VEVENT` text exactly as it appeared in
    /// the feed (folding and unknown properties included) — provenance for
    /// `domain::Event::raw_ical` (DESIGN §11).
    pub raw_vevent: String,
}

impl ParsedEvent {
    /// Copies the parsed content onto a domain event. Identity, provenance
    /// (`origin`/`ownership`/`calendar_source_id`), the federation flag,
    /// and timestamps are deliberately untouched — those belong to the
    /// sync-plan layer and storage.
    pub fn apply_to(&self, event: &mut domain::Event) {
        event.title = self.title.clone();
        event.description = self.description.clone();
        event.timezone = self.timezone.clone();
        event.dtstart = self.dtstart;
        event.dtend = self.dtend;
        event.recurrence = self.recurrence.clone();
        event.status = self.status;
        event.location.name = self.location_name.clone();
        event.ical_uid = Some(self.uid.clone());
        event.ical_sequence = Some(self.sequence);
        event.raw_ical = Some(self.raw_vevent.clone());
    }
}

/// A VEVENT that could not be mapped; the feed as a whole still parses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedComponent {
    pub uid: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedFeed {
    pub events: Vec<ParsedEvent>,
    pub skipped: Vec<SkippedComponent>,
}

/// Parses an `.ics` document into [`ParsedEvent`]s. Individual VEVENTs
/// missing required fields (UID, DTSTART) are skipped with a reason;
/// unknown properties and components (VTIMEZONE, X-…) are ignored.
pub fn parse_feed(ics: &str) -> Result<ParsedFeed, IcalError> {
    let calendar =
        Calendar::from_str(ics).map_err(|e| IcalError::InvalidDocument(e.to_string()))?;
    let raw_spans = raw_vevent_spans(ics);

    let mut feed = ParsedFeed::default();
    for (idx, component) in calendar
        .iter()
        .filter_map(|c| match c {
            CalendarComponent::Event(e) => Some(e),
            _ => None,
        })
        .enumerate()
    {
        let raw = raw_spans.get(idx).cloned().unwrap_or_default();
        match parse_vevent(component, raw) {
            Ok(ev) => feed.events.push(ev),
            Err(reason) => feed.skipped.push(SkippedComponent {
                uid: component.get_uid().map(str::to_owned),
                reason,
            }),
        }
    }
    Ok(feed)
}

fn parse_vevent(ev: &IcalEvent, raw_vevent: String) -> Result<ParsedEvent, String> {
    let uid = ev
        .get_uid()
        .map(str::to_owned)
        .ok_or_else(|| "missing UID".to_owned())?;
    let start_prop = ev.get_start().ok_or_else(|| "missing DTSTART".to_owned())?;

    let (dtstart, timezone, all_day) = resolve_start(&start_prop)?;
    let event_tz: Tz = timezone.parse().unwrap_or(Tz::UTC);

    let dtend = match ev.get_end() {
        Some(end_prop) => resolve_in_zone(&end_prop, event_tz)?,
        None => match ev.property_value("DURATION").and_then(parse_duration) {
            Some(d) => dtstart + d,
            None if all_day => dtstart + Duration::days(1),
            None => dtstart,
        },
    };
    if dtend < dtstart {
        return Err("DTEND before DTSTART".to_owned());
    }

    let recurrence = parse_recurrence(ev, event_tz)?;

    let status = match ev.get_status() {
        Some(icalendar::EventStatus::Cancelled) => domain::EventStatus::Cancelled,
        _ => domain::EventStatus::Scheduled,
    };

    let recurrence_id = match ev.get_recurrence_id() {
        Some(rid) => Some(resolve_in_zone(&rid, event_tz)?),
        None => None,
    };

    Ok(ParsedEvent {
        uid,
        sequence: ev.get_sequence().map(|s| s as i32).unwrap_or(0),
        title: unescape_text(ev.get_summary().unwrap_or_default()),
        description: unescape_text(ev.get_description().unwrap_or_default()),
        timezone,
        dtstart,
        dtend,
        all_day,
        recurrence,
        status,
        location_name: unescape_text(ev.get_location().unwrap_or_default()),
        recurrence_id,
        raw_vevent,
    })
}

/// Resolves DTSTART, also deciding the event's zone and all-day-ness.
fn resolve_start(dpt: &DatePerhapsTime) -> Result<(DateTime<Utc>, String, bool), String> {
    match dpt {
        DatePerhapsTime::Date(date) => Ok((all_day_start(*date), "UTC".to_owned(), true)),
        DatePerhapsTime::DateTime(cdt) => {
            let (instant, zone) = resolve_calendar_date_time(cdt, Tz::UTC)?;
            Ok((instant, zone, false))
        }
    }
}

/// Resolves a date-or-datetime in an already-known event zone (DTEND,
/// RECURRENCE-ID, EXDATE/RDATE values).
fn resolve_in_zone(dpt: &DatePerhapsTime, event_tz: Tz) -> Result<DateTime<Utc>, String> {
    match dpt {
        DatePerhapsTime::Date(date) => Ok(all_day_start(*date)),
        DatePerhapsTime::DateTime(cdt) => Ok(resolve_calendar_date_time(cdt, event_tz)?.0),
    }
}

fn resolve_calendar_date_time(
    cdt: &icalendar::CalendarDateTime,
    floating_tz: Tz,
) -> Result<(DateTime<Utc>, String), String> {
    use icalendar::CalendarDateTime as Cdt;
    match cdt {
        Cdt::Utc(dt) => Ok((*dt, "UTC".to_owned())),
        // Floating: interpreted in the given zone (UTC for DTSTART; the
        // event's zone for dependent values). See crate docs.
        Cdt::Floating(naive) => Ok((
            local_to_utc(*naive, floating_tz)?,
            floating_tz.name().to_owned(),
        )),
        Cdt::WithTimezone { date_time, tzid } => match tzid.parse::<Tz>() {
            Ok(tz) => Ok((local_to_utc(*date_time, tz)?, tz.name().to_owned())),
            // Unknown (non-IANA) TZID: interpret as UTC; raw is retained.
            Err(_) => Ok((Utc.from_utc_datetime(date_time), "UTC".to_owned())),
        },
    }
}

/// Local wall time → UTC instant. Ambiguous (fall-back) resolves earliest;
/// nonexistent (spring-forward gap) shifts forward one hour.
fn local_to_utc(naive: NaiveDateTime, tz: Tz) -> Result<DateTime<Utc>, String> {
    match tz.from_local_datetime(&naive) {
        chrono::LocalResult::Single(dt) => Ok(dt.with_timezone(&Utc)),
        chrono::LocalResult::Ambiguous(earliest, _) => Ok(earliest.with_timezone(&Utc)),
        chrono::LocalResult::None => tz
            .from_local_datetime(&(naive + Duration::hours(1)))
            .earliest()
            .map(|dt| dt.with_timezone(&Utc))
            .ok_or_else(|| format!("unresolvable local time {naive} in {}", tz.name())),
    }
}

fn all_day_start(date: NaiveDate) -> DateTime<Utc> {
    Utc.from_utc_datetime(&date.and_time(NaiveTime::MIN))
}

fn parse_recurrence(ev: &IcalEvent, event_tz: Tz) -> Result<Option<domain::Recurrence>, String> {
    let Some(rrule) = ev.property_value("RRULE") else {
        return Ok(None);
    };
    let exdates = collect_date_list(ev, "EXDATE", event_tz)?;
    let rdates = collect_date_list(ev, "RDATE", event_tz)?;
    Ok(Some(domain::Recurrence {
        rrule: rrule.to_owned(),
        exdates,
        rdates,
    }))
}

/// EXDATE/RDATE: multi-valued properties, each line holding comma-separated
/// values with optional TZID / VALUE=DATE parameters.
fn collect_date_list(
    ev: &IcalEvent,
    key: &str,
    event_tz: Tz,
) -> Result<Vec<DateTime<Utc>>, String> {
    let mut out = Vec::new();
    let Some(props) = ev.multi_properties().get(key) else {
        return Ok(out);
    };
    for prop in props {
        let tz: Tz = prop
            .params()
            .get("TZID")
            .map(|p| p.value().parse::<Tz>().unwrap_or(Tz::UTC))
            .unwrap_or(event_tz);
        for chunk in prop.value().split(',') {
            let chunk = chunk.trim();
            if chunk.is_empty() {
                continue;
            }
            out.push(parse_date_value(chunk, tz)?);
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

fn parse_date_value(s: &str, tz: Tz) -> Result<DateTime<Utc>, String> {
    if let Some(stripped) = s.strip_suffix('Z') {
        let naive = NaiveDateTime::parse_from_str(stripped, "%Y%m%dT%H%M%S")
            .map_err(|_| format!("bad UTC date-time {s:?}"))?;
        return Ok(Utc.from_utc_datetime(&naive));
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%S") {
        return local_to_utc(naive, tz);
    }
    if let Ok(date) = NaiveDate::parse_from_str(s, "%Y%m%d") {
        return Ok(all_day_start(date));
    }
    Err(format!("unrecognized date value {s:?}"))
}

/// RFC 5545 DURATION (`P15DT5H0M20S`, `P7W`, leading sign allowed).
fn parse_duration(s: &str) -> Option<Duration> {
    let s = s.trim();
    let (sign, rest) = match s.as_bytes().first()? {
        b'-' => (-1i64, &s[1..]),
        b'+' => (1, &s[1..]),
        _ => (1, s),
    };
    let rest = rest.strip_prefix('P')?;
    let mut seconds: i64 = 0;
    let mut num = String::new();
    let mut in_time = false;
    for c in rest.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => num.push(c),
            'W' | 'D' | 'H' | 'M' | 'S' => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                seconds += n * match (c, in_time) {
                    ('W', _) => 604_800,
                    ('D', _) => 86_400,
                    ('H', _) => 3_600,
                    ('M', true) => 60,
                    ('S', _) => 1,
                    // 'M' outside a time section would be months, which
                    // RFC 5545 durations do not allow.
                    _ => return None,
                };
            }
            _ => return None,
        }
    }
    if !num.is_empty() {
        return None;
    }
    Some(Duration::seconds(sign * seconds))
}

/// RFC 5545 TEXT unescaping (`\n`, `\,`, `\;`, `\\`). The `icalendar`
/// parser returns property values verbatim.
fn unescape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') | Some('N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// Extracts each raw `BEGIN:VEVENT..END:VEVENT` span byte-losslessly, in
/// document order (matching `Calendar::iter`'s event order).
fn raw_vevent_spans(ics: &str) -> Vec<String> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    let mut pos = 0;
    for line in ics.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.eq_ignore_ascii_case("BEGIN:VEVENT") && start.is_none() {
            start = Some(pos);
        }
        pos += line.len();
        if trimmed.eq_ignore_ascii_case("END:VEVENT")
            && let Some(s) = start.take()
        {
            spans.push(ics[s..pos].to_owned());
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrap(vevent: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//test//EN\r\n{vevent}END:VCALENDAR\r\n")
    }

    #[test]
    fn parses_utc_event() {
        let ics = wrap(
            "BEGIN:VEVENT\r\nUID:a@x\r\nDTSTART:20260310T190000Z\r\nDTEND:20260310T210000Z\r\nSUMMARY:Rope Lab\r\nDESCRIPTION:Bring rope\\, please\r\nLOCATION:The Hall\r\nSEQUENCE:3\r\nEND:VEVENT\r\n",
        );
        let feed = parse_feed(&ics).unwrap();
        assert_eq!(feed.skipped, vec![]);
        let ev = &feed.events[0];
        assert_eq!(ev.uid, "a@x");
        assert_eq!(ev.sequence, 3);
        assert_eq!(ev.title, "Rope Lab");
        assert_eq!(ev.description, "Bring rope, please");
        assert_eq!(ev.location_name, "The Hall");
        assert_eq!(ev.timezone, "UTC");
        assert!(!ev.all_day);
        assert_eq!(ev.dtstart.to_rfc3339(), "2026-03-10T19:00:00+00:00");
        assert_eq!(ev.dtend.to_rfc3339(), "2026-03-10T21:00:00+00:00");
        assert!(ev.raw_vevent.starts_with("BEGIN:VEVENT"));
        assert!(ev.raw_vevent.trim_end().ends_with("END:VEVENT"));
    }

    #[test]
    fn parses_tzid_event_across_dst() {
        // 2026-03-08 02:30 does not exist in America/Los_Angeles
        // (spring-forward); convention shifts it forward one hour.
        let ics = wrap(
            "BEGIN:VEVENT\r\nUID:tz@x\r\nDTSTART;TZID=America/Los_Angeles:20260308T023000\r\nDTEND;TZID=America/Los_Angeles:20260308T043000\r\nSUMMARY:Gap\r\nEND:VEVENT\r\n",
        );
        let ev = &parse_feed(&ics).unwrap().events[0];
        assert_eq!(ev.timezone, "America/Los_Angeles");
        assert_eq!(ev.dtstart.to_rfc3339(), "2026-03-08T10:30:00+00:00");
    }

    #[test]
    fn parses_all_day_and_defaults_end() {
        let ics = wrap(
            "BEGIN:VEVENT\r\nUID:d@x\r\nDTSTART;VALUE=DATE:20260601\r\nSUMMARY:Pride Picnic\r\nEND:VEVENT\r\n",
        );
        let ev = &parse_feed(&ics).unwrap().events[0];
        assert!(ev.all_day);
        assert_eq!(ev.dtstart.to_rfc3339(), "2026-06-01T00:00:00+00:00");
        assert_eq!(ev.dtend - ev.dtstart, Duration::days(1));
    }

    #[test]
    fn parses_duration_when_no_dtend() {
        let ics = wrap(
            "BEGIN:VEVENT\r\nUID:dur@x\r\nDTSTART:20260310T190000Z\r\nDURATION:PT1H30M\r\nSUMMARY:D\r\nEND:VEVENT\r\n",
        );
        let ev = &parse_feed(&ics).unwrap().events[0];
        assert_eq!(ev.dtend - ev.dtstart, Duration::minutes(90));
    }

    #[test]
    fn parses_recurrence_with_multiline_exdate() {
        let ics = wrap(
            "BEGIN:VEVENT\r\nUID:r@x\r\nDTSTART;TZID=America/Los_Angeles:20260106T190000\r\nDTEND;TZID=America/Los_Angeles:20260106T210000\r\nRRULE:FREQ=WEEKLY;BYDAY=TU\r\nEXDATE;TZID=America/Los_Angeles:20260113T190000\r\nEXDATE;TZID=America/Los_Angeles:20260120T190000,20260127T190000\r\nRDATE:20260301T030000Z\r\nSUMMARY:Weekly\r\nEND:VEVENT\r\n",
        );
        let ev = &parse_feed(&ics).unwrap().events[0];
        let rec = ev.recurrence.as_ref().unwrap();
        assert_eq!(rec.rrule, "FREQ=WEEKLY;BYDAY=TU");
        assert_eq!(rec.exdates.len(), 3);
        assert_eq!(rec.exdates[0].to_rfc3339(), "2026-01-14T03:00:00+00:00");
        assert_eq!(rec.rdates.len(), 1);
    }

    #[test]
    fn cancelled_status_and_recurrence_id() {
        let ics = wrap(
            "BEGIN:VEVENT\r\nUID:r@x\r\nDTSTART;TZID=America/Los_Angeles:20260113T190000\r\nDTEND;TZID=America/Los_Angeles:20260113T210000\r\nRECURRENCE-ID;TZID=America/Los_Angeles:20260113T190000\r\nSTATUS:CANCELLED\r\nSUMMARY:Weekly\r\nEND:VEVENT\r\n",
        );
        let ev = &parse_feed(&ics).unwrap().events[0];
        assert_eq!(ev.status, domain::EventStatus::Cancelled);
        assert_eq!(
            ev.recurrence_id.unwrap().to_rfc3339(),
            "2026-01-14T03:00:00+00:00"
        );
    }

    #[test]
    fn unknown_properties_and_tzid_do_not_break() {
        let ics = wrap(
            "BEGIN:VEVENT\r\nUID:odd@x\r\nDTSTART;TZID=Pacific Standard Time:20260310T190000\r\nX-WEIRD-PROP;PARAM=1:junk value\r\nSUMMARY:Odd\r\nEND:VEVENT\r\n",
        );
        let feed = parse_feed(&ics).unwrap();
        assert_eq!(feed.events.len(), 1);
        // Unknown TZID convention: interpreted as UTC.
        assert_eq!(feed.events[0].timezone, "UTC");
        assert_eq!(
            feed.events[0].dtstart.to_rfc3339(),
            "2026-03-10T19:00:00+00:00"
        );
        assert!(feed.events[0].raw_vevent.contains("X-WEIRD-PROP"));
    }

    #[test]
    fn missing_uid_is_skipped_not_fatal() {
        let ics = wrap(
            "BEGIN:VEVENT\r\nDTSTART:20260310T190000Z\r\nSUMMARY:NoUid\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:ok@x\r\nDTSTART:20260311T190000Z\r\nSUMMARY:Ok\r\nEND:VEVENT\r\n",
        );
        let feed = parse_feed(&ics).unwrap();
        assert_eq!(feed.events.len(), 1);
        assert_eq!(feed.events[0].uid, "ok@x");
        assert_eq!(feed.skipped.len(), 1);
        assert!(feed.skipped[0].reason.contains("UID"));
    }

    #[test]
    fn raw_spans_are_byte_exact() {
        let vevent = "BEGIN:VEVENT\r\nUID:raw@x\r\nDTSTART:20260310T190000Z\r\nX-CUSTOM:folded line that is quite long and will stay exactl\r\n y as it appeared\r\nSUMMARY:Raw\r\nEND:VEVENT\r\n";
        let ics = wrap(vevent);
        let feed = parse_feed(&ics).unwrap();
        assert_eq!(feed.events[0].raw_vevent, vevent);
    }

    #[test]
    fn duration_parser_handles_weeks_and_signs() {
        assert_eq!(parse_duration("P7W"), Some(Duration::weeks(7)));
        assert_eq!(parse_duration("-PT30M"), Some(Duration::minutes(-30)));
        assert_eq!(
            parse_duration("P15DT5H0M20S"),
            Some(Duration::seconds(15 * 86_400 + 5 * 3_600 + 20))
        );
        assert_eq!(parse_duration("P1M"), None); // months not allowed
    }
}
