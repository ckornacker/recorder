# 0001. Share a local Rust pipeline across frontends

**Accepted**

## Context

Meetings can contain confidential material. Desktop users need to process them
offline, and the CLI and GNOME extension need consistent behavior when a job
starts, stops or fails.

## Decision

Keep meeting content on the machine. The [Rust library](../../src/lib.rs)
owns each job. The [CLI](../../src/main.rs) exposes the same operations through
[JSONL events](../integration.md). The GNOME extension queries
model choices with `--capabilities` and passes a snapshot of its settings to
[one CLI process per recording](../../gnome-extension/recorder.js).

The [asset cache](../../src/assets.rs) verifies runtimes and models against
[pinned sizes and hashes](../../assets.json). In offline mode, missing or
invalid required assets fail locally.

## Consequences

Frontends share inference, cancellation and export logic without running a
service. They depend on stable option names and event semantics. Offline use
requires preparing the cache, and users control access to plaintext exports.
