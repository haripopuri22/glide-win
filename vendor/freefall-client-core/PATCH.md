# glide-win's change to Freefall's client core

Freefall's `freefall-client-core` (MIT, Copyright (c) 2026 Freefall
contributors), from https://github.com/walidboulanouar/freefall at rev
2c67a77efcbe2b9241bc88e3819b78595f016530, `clients/core`, with two changes:

- `src/session.rs`: `Opener` and `Client::set_opener`. Upstream answers
  `open "Name"` with "this client cannot open apps or folders yet" in every
  mode that acts. With an opener set, the session calls it instead. The
  Private-mode check before it (only the target app may be opened) and the
  dry-run plan are unchanged.
- `src/session.rs`: `Client::received`, every command line the brain sent,
  so glide can show what it was asked to do (`GLIDE_TRACE=1`).

Everything else is upstream's code as it was. `Cargo.toml` spells out the
workspace values it inherited. glide-win builds against this copy through
`[patch]` in its own Cargo.toml; drop it once upstream has a launcher.
