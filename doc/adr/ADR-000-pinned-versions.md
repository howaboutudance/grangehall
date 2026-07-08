# ADR-000: Pinned versions (Run 1)

**Status:** accepted · **Date:** 2026-07-07

IMPLEMENTATION_PLAN §2 locks the stack at the major/minor level and directs
exact versions to be resolved at scaffold time and recorded here. These are
the resolved versions; they do not float without a superseding ADR.

## Toolchain

| Tool | Version |
|---|---|
| Rust (stable, edition 2024) | 1.95.0 (`rust-toolchain.toml`) |
| buf | 1.71.0 |
| pnpm | 10.34.4 (pinned via root `packageManager`) |
| Node | 22.x |
| PostgreSQL | `postgis/postgis:16-3.4` |

## Rust crates (workspace-pinned; resolved in `Cargo.lock`)

| Crate | Version | Note |
|---|---|---|
| axum | 0.8.9 | plan: 0.8.x |
| tokio | 1.52.3 | |
| sqlx | 0.8.6 | plan locks 0.8.x; 0.9.0 exists but `underway` 0.2.0 requires `^0.8.2` |
| underway | 0.2.0 | Postgres-backed queue, transactional enqueue (DESIGN §8) |
| tonic / tonic-prost / tonic-web | 0.14.6 | ADR-001 |
| prost / prost-types | 0.14.4 | |
| rrule | 0.14.0 | |
| icalendar | 0.17.12 | |
| argon2 | 0.5.3 | latest stable; 0.6 is still RC |
| chrono / chrono-tz | 0.4.45 / 0.10.4 | |
| uuid | 1.23.4 | |
| tower-http | 0.6.11 | |
| proptest | 1.11.0 | |
| reqwest | 0.12.28 | rustls, no openssl |
| protoc-bin-vendored | 3.1.0 | hermetic protoc for build.rs (ADR-001) |

## Frontend (resolved in `pnpm-lock.yaml`)

| Package | Version |
|---|---|
| react / react-dom | 18.3.1 |
| vite | 6.x |
| typescript | 5.8.x |
| @connectrpc/connect, @connectrpc/connect-web | 2.1.2 |
| @bufbuild/protobuf | 2.12.1 |
| tailwindcss + @tailwindcss/vite | 4.3.2 |
| vitest | 3.2.7 |
| @playwright/test | 1.61.1 |
| eslint + typescript-eslint | 9.x / 8.x |
| buf TS codegen plugin | buf.build/bufbuild/es:v2.2.5 (pinned in `buf.gen.yaml`) |

## Consequences

- `Cargo.lock` and `pnpm-lock.yaml` are committed and are the byte-level
  source of truth; this table is the human-readable commitment.
- Upgrading any row requires an ADR superseding this one (plan §2).
