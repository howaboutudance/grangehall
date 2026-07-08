# ADR-001: Connect-serving approach — tonic + tonic-web, Connect-ES client over gRPC-Web

**Status:** accepted · **Date:** 2026-07-07

## Context

IMPLEMENTATION_PLAN §2 requires the private API to be browser-callable
without an Envoy/proxy sidecar, with the decision between a Connect-native
Rust crate and `tonic` + gRPC-Web left to scaffold time.

Candidates evaluated:

1. **`axum-connect` 0.5.3** — speaks the Connect protocol natively.
   Community-maintained, pre-1.0, pinned to prost `>=0.13, <0.14`, own
   codegen path outside buf/tonic conventions.
2. **`tonic` 0.14.6 + `tonic-web` 0.14.6** — the ecosystem-standard gRPC
   stack; `tonic-web` performs gRPC-Web translation **in-process** (no
   sidecar), and axum 0.8 interop is first-class. The frontend uses
   `createGrpcWebTransport` from `@connectrpc/connect-web` — the same
   Connect-ES client library the plan names, speaking its gRPC-Web
   transport instead of the Connect transport.

## Decision

Option 2: `tonic` + `tonic-prost` + `tonic-web`, served on the same axum
0.8 host as the public routes and static frontend. The frontend uses
Connect-ES (`@connectrpc/connect` + `@connectrpc/connect-web`) with the
gRPC-Web transport.

Rust proto codegen is cargo-native (`tonic-prost-build` in
`crates/server/build.rs`, hermetic via `protoc-bin-vendored`); **buf**
owns lint, breaking-change gating, and TypeScript codegen
(`buf.gen.yaml` → `frontend/src/gen`, committed and freshness-checked in
CI).

## Rationale

- The plan's *requirement* is "browser-callable without Envoy" — satisfied
  in-process by `tonic-web`.
- Maturity: tonic is the maintained, widely-deployed option; axum-connect
  is pre-1.0, lags prost by a major version, and would put the API
  transport on an unmaintained-risk path.
- Session-cookie auth works unchanged: gRPC-Web calls are ordinary
  same-origin `fetch` requests, so httpOnly cookies flow with them and
  `Set-Cookie` can be issued from tonic response metadata.

## Consequences

- Unary RPCs only in Run 1 (all six services are unary), which gRPC-Web
  supports fully over HTTP/1.1.
- If a true Connect-protocol server becomes desirable later, the proto
  contract is unchanged; only the transport wiring in `server` and the
  frontend transport constructor would swap.
