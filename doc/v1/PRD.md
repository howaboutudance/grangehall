# Product Requirements Document — Single-Tenant Community Event Server

**Status:** approved for design
**Audience:** product stakeholders, implementers, technical reviewers
**Companion document:** `DESIGN.md` (technical design). This PRD defines *what* and *why*; the design doc defines *how*. Scope decisions here map one-to-one to the design doc's decision ledger.

**Revision history:**
- **R2 (this revision) — incorporates an adversarial review.** *Changed:* an RSVP now **requires an email address** (phone is optional), because email is the only channel that can deliver the accountless self-edit link in v1 — this closes a contradiction in which a phone-only guest could never manage their own RSVP (§6.5). *Added:* explicit behavior for unconfirmed RSVPs (§6.5), a **data durability & recovery** non-functional requirement covering the consent ledger (§7), and a **security & authentication** non-functional requirement (§7).

---

## 1. Overview

A self-hostable web application that lets a single community organization publish its events once and have them reach people through three channels simultaneously: a public web page, standard calendar subscriptions, and the Fediverse (the network of interoperating social servers such as Mastodon, which speak the ActivityPub protocol). It collects RSVPs without requiring attendees to create accounts, displays attendance in a privacy-respecting way, and consolidates the external logistics links an event accumulates (ticketing, photo albums, livestreams).

The product is deliberately scoped to **one organization per deployment**. It is not a hosted platform; it is software an organization runs for itself.

---

## 2. Problem & context

Community event organizers — the initial context is queer and leather community organizations — currently choose between three unsatisfying options:

- **Large commercial platforms** (e.g. Meta Events) carry surveillance and content-moderation baggage that these communities actively avoid, and lock event data inside a walled garden.
- **Consumer event apps** (e.g. Partiful) are friendly and frictionless but proprietary, non-federated, non-self-hostable, and do not export to calendar standards.
- **Mobilizon**, the established open-source federated events tool, is built around multiple groups per instance and full two-way federation. It is operationally heavy and architecturally broader than a single organization needs.

The gap: a **single-organization, self-hostable event publisher** that speaks open standards (calendar subscriptions and ActivityPub), offers **frictionless accountless RSVP**, and respects attendee privacy by default. This product fills that gap.

---

## 3. Goals

- Publish an event once and syndicate it to Fediverse followers and calendar subscribers in a single action.
- Optionally ingest an organization's existing calendar (via an iCalendar subscription URL) as a source of events.
- Support recurring events where each occurrence is individually addressable.
- Enable frictionless RSVP with no account, using a display alias plus a single contact method.
- Present attendance publicly without exposing any personally identifying information.
- Consolidate external logistics links per event or per occurrence.
- Notify attendees who have opted in, by email and web-push.
- Run on modest, self-owned infrastructure without mandatory dependence on managed cloud services.

---

## 4. Non-goals (v1)

Explicitly out of scope for the first release. Several are wired as extension points in the design (see the design doc's "Open seams"); listing them here prevents scope creep and sets reviewer expectations.

- **Multi-tenant hosting.** One organization per deployment; no shared instance serving multiple groups.
- **Ingesting or aggregating remote Fediverse events.** Federation is outbound (we publish); we do not subscribe to other servers' events.
- **RSVP from remote Fediverse actors.** Followers can follow and boost; they cannot RSVP from their home server in v1.
- **Two-way calendar sync (CalDAV).** v1 reads iCalendar subscription feeds only.
- **SMS notifications.** Deferred; the consent record needed to enable it lawfully later is nonetheless captured from day one.
- **Hosted photo galleries or media hosting.** Albums are external links only.
- **Embedded ticket checkout or payment processing.** Ticketing is external links only.
- **Multi-user roles / permissions.** A single organizer/admin identity in v1.
- **Native mobile applications.** Web only.

---

## 5. Users

**Organizer (admin).** Runs the deployment for their organization. Creates and edits events, connects calendar sources, sends notifications, and is the only role that can see attendee contact information. Assumed to be a single trusted individual or a small trusted group sharing one admin identity in v1.

**Community member / guest.** Discovers events via the public web page, a subscribed calendar, or the Fediverse. RSVPs under a chosen alias with one contact method. Can later update or cancel their own RSVP. Never required to create an account.

**Fediverse follower.** Follows the organization's group account from a Mastodon-compatible server. Receives new and updated events in their feed and can boost or like them. Cannot RSVP from their home server in v1.

---

## 6. Functional requirements

Grouped by capability. Each requirement is written to be independently testable.

### 6.1 Publishing & syndication
- An organizer can create an event with, at minimum, a title, description, start and end time, time zone, and location.
- On creation, an event becomes visible on the public web page, included in the calendar subscription feed, and delivered to the organization's Fediverse followers.
- Editing an event propagates the update to followers and to calendar subscribers.
- Cancelling an event propagates a cancellation to followers and calendar subscribers.
- Delivery to followers must be reliable: a transient failure to reach a follower's server must be retried, not silently dropped.

### 6.2 Calendar subscription (export)
- The system exposes a stable calendar feed URL that community members can subscribe to in standard calendar applications (e.g. Apple Calendar, Google Calendar).
- Subscribed events reflect subsequent edits and cancellations without manual re-subscription.
- Individual events can be downloaded as a standard calendar file.

### 6.3 Calendar ingest (source)
- An organizer can connect an existing iCalendar subscription URL as an event source.
- Events from a connected source are mirrored into the system and re-published under the organization's account (the organization acts as the community aggregator for that calendar).
- Ingested events are read-only mirrors by default. An organizer can explicitly *adopt* an ingested event to take local ownership, after which future syncs do not overwrite it.
- Re-syncing a source must not clobber locally adopted changes.
- The ingest mechanism is designed so that a future two-way protocol (CalDAV) can be added as an alternative source type without redesign.

### 6.4 Recurring events
- An organizer can define an event that recurs on a schedule.
- Each occurrence of a recurring event is individually addressable: it has its own public page, its own RSVP list, and its own set of external links.
- An organizer can cancel a single occurrence without affecting the rest of the series.
- An organizer can modify a single occurrence (e.g. change its time) without affecting the rest of the series.
- Changes to a series' schedule must not destroy RSVPs or overrides already attached to specific occurrences.

### 6.5 RSVP
- A guest can RSVP to a specific occurrence by providing a display alias, a **required email address**, an optional phone number, and a status (such as going, maybe, not going, or waitlisted).
- Email is required because it is the only contact channel that can be confirmed and can deliver the self-service edit link in v1; a phone-only RSVP would leave the guest with no way to manage their own record.
- Email is confirmed via a link sent to the address. Phone numbers, when provided, are collected but not confirmed in v1 (no confirmation channel exists until SMS is added).
- An RSVP is unconfirmed until the guest follows the email link. **Unconfirmed RSVPs do not count toward the public headcount, do not reserve capacity, and are removed after a bounded timeout.**
- A guest can update or cancel their own confirmed RSVP via a link, without an account.
- Public viewers see only aliases and aggregate headcounts (confirmed RSVPs only).
- Organizers can see attendee contact information in order to coordinate.

### 6.6 External links
- An organizer can attach labeled external links to an event or to a specific occurrence.
- Link categories include presale, door, general ticket, album, stream, and other.
- Links are ordered for display.

### 6.7 Notifications (blast)
- An organizer can send a message to opted-in attendees of an event, via email and/or web-push.
- Only contacts who have affirmatively opted in are messaged.
- Each opt-in is recorded with a timestamp for accountability.
- An organizer can preview a blast, including the recipient count, before sending.

### 6.8 Administration
- A single organizer/admin identity authenticates to all management functions.
- An organizer can configure the organization's public identity: display name, handle, description, and avatar.

---

## 7. Non-functional requirements

**Privacy.** Personally identifying information (real names, email addresses, phone numbers) must never be retrievable from any unauthenticated surface. This is a guarantee enforced at the system's interface boundary, not merely hidden in the user interface.

**Consent & legal posture.** Sending any message requires a recorded opt-in from the recipient. A consent record is maintained from first release so that adding SMS later is lawful (consistent with opt-in requirements such as those under U.S. TCPA rules). Phone numbers remain flagged unverified until a confirmation channel exists.

**Data durability & recovery.** Because the system runs on a single self-owned host, application data — and in particular the consent ledger, which is a compliance record — must not be recoverable only from that host's local disk. Data is backed up off the host on a schedule, and recovery from backup is a documented, periodically tested procedure. A backup that has never been restored does not count as protection.

**Security & authentication.** Access to all management functions and to any attendee contact information is gated behind an administrator credential. Credentials are never stored in a recoverable form, sign-in is resistant to automated guessing, and sessions can be revoked. Because this credential is the sole gatekeeper of attendee privacy, its compromise is treated as the system's primary security risk. Internet-facing surfaces (RSVP submission, the federation inbox) are protected against flooding and malformed-input abuse.

**Self-hostability.** The system runs on a single modest, self-owned host using containers. It must not require managed cloud services to function, beyond optional object storage for attachments and an optional tunnel for public ingress.

**Single-tenancy.** Exactly one organization per deployment. The organization's identity is deployment configuration, not application data. Standing up a second organization means a second deployment.

**Standards compliance.** Events must be consumable as standard iCalendar data and publishable via ActivityPub so that mainstream Fediverse servers interoperate without special-casing.

**Portability.** Deployment artifacts are authored so the system can migrate from a single-host container runtime to a small orchestrator later without redesign.

**Durability.** Publishing and federation actions must not be silently lost; the system retries delivery on transient failure.

**Content governance (editorial).** Link labels and event copy must avoid regulated language (for example, language that bundles alcohol with admission, which can violate beverage-control regulations). This is an editorial guideline applied by organizers, not an automated system feature.

---

## 8. Scope summary: v1 vs deferred

| Capability | v1 | Deferred |
|---|---|---|
| Publish to web + calendar feed + Fediverse | ✅ | |
| iCalendar subscription ingest (read-only mirror + adopt) | ✅ | |
| Recurring events, per-occurrence addressing | ✅ | |
| Accountless local RSVP (alias + contact) | ✅ | |
| Privacy-respecting public attendance | ✅ | |
| External ticket/album/stream links | ✅ | |
| Email + web-push notifications with consent | ✅ | |
| Federated RSVP from remote actors | | ⏳ |
| CalDAV two-way sync | | ⏳ |
| SMS notifications | | ⏳ (consent captured now) |
| Attendee accounts / deduplication | | ⏳ |
| Hosted galleries, embedded payments, multi-tenant, mobile apps | | Out of scope |

---

## 9. Success criteria

- An organizer can stand up a deployment for their organization and, in a single publish action, produce an event that renders on the public web page, appears in a subscribed calendar application, and reaches a Fediverse follower.
- A guest can complete an RSVP in under a minute with no account.
- No personally identifying information is retrievable from any unauthenticated surface.
- A notification blast reaches only recipients who have opted in.
- The organization's own existing iCalendar feed can be connected and its events mirrored and republished.

---

## 10. Phasing

- **Phase 0 — Local publishing.** Event creation (including recurrence), public web page, calendar subscription export, accountless RSVP, external links.
- **Phase 1 — Federation & notifications.** ActivityPub outbound publishing, follower delivery, email and web-push blasts with consent capture.
- **Phase 2 — Deferred seams (post-v1).** Federated RSVP, CalDAV source type, SMS, attendee accounts and deduplication.

---

## 11. Glossary

- **ActivityPub** — the open protocol that lets independent social servers ("the Fediverse") exchange posts, follows, and other activities.
- **Actor** — an ActivityPub identity that can be followed and can publish. Here, the organization is represented by a single group actor.
- **Fediverse** — the interoperating network of ActivityPub servers (Mastodon and others).
- **iCalendar / `.ics`** — the standard file format and data model for calendar events; what calendar apps subscribe to.
- **iCalendar subscription** — a URL a calendar app polls to receive updated events; read-only.
- **CalDAV** — a richer, two-way calendar protocol (deferred).
- **Recurrence** — a rule defining that an event repeats on a schedule.
- **Occurrence (instance)** — a single dated realization of a recurring event.
- **RSVP** — a guest's indication of attendance for a specific occurrence.
- **Alias** — a public display name chosen by a guest; distinct from their real identity and contact.
- **Consent ledger** — the timestamped record of who opted in to being contacted, on which channel.
- **Single-tenant** — one organization per deployment.
- **Outbound federation** — the system publishes to the Fediverse but does not ingest remote events.
- **Boost** — a Fediverse re-share (analogous to a repost).
