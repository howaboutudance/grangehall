# Grange Hall

A single-tenant community event server: publish an event once and it
reaches a public web page, standard calendar subscriptions, and (Run 2)
the Fediverse — with accountless, privacy-respecting RSVP.

Governing documents (v1): [`doc/v1/PRD.md`](doc/v1/PRD.md) (scope),
[`doc/v1/DESIGN.md`](doc/v1/DESIGN.md) (shape),
[`doc/v1/IMPLEMENTATION_PLAN.md`](doc/v1/IMPLEMENTATION_PLAN.md) (sequence).
Decisions made during implementation live in [`doc/adr/`](doc/adr/).

**License:** AGPL-3.0-only.

## Run it

```sh
podman build -t localhost/grangehall/server:dev -f deploy/Containerfile .
podman kube play deploy/kube.yaml
open http://localhost:8080          # admin: admin / grangehall-dev-password (dev default)
```

## Develop

```sh
scripts/dev-db.sh up                # PostGIS on localhost:5433
export DATABASE_URL="$(scripts/dev-db.sh url)"
cargo run -p server                 # API + public routes on :8080
pnpm --dir frontend dev             # Vite dev server, proxies to :8080
```

Checks mirror CI: `cargo fmt --all --check && cargo clippy --workspace
--all-targets -- -D warnings && cargo test --workspace`, `buf lint`,
`pnpm --dir frontend typecheck lint test build`.

## Layout

Rust workspace under `crates/` (dependency direction strictly inward to
`domain`); proto contracts under `proto/events/v1` (the source of truth
for the private API); React frontend under `frontend/`; deployment
manifest under `deploy/`. The `federation` crate is an intentionally
empty shell in Run 1 (IMPLEMENTATION_PLAN §1).
