---
core.name: Unbill Storage
core.desc: The persistence boundary for ledger snapshots, metadata, and local device data.
core.category:
  - core.concept
core.belongs:
  - storage
  - workspace-layout
core.refines:
  - shared-and-local-state
---

`unbill-storage` defines the persistence boundary.
It stores whole-ledger Automerge snapshots,
lightweight ledger metadata,
and device-local metadata.
It also stores device-local accounts, per-ledger grants, and hashed sessions.
`AccountRecord` includes the persisted `is_admin` flag. Creating an account
defaults that flag to false; password changes preserve it.

```mermaid
flowchart TB
    Store["LedgerStore"]
    subgraph LedgerData["Ledger data"]
        Meta["Ledger metadata"]
        Snapshot["Automerge snapshot"]
    end
    subgraph DeviceData["Device-local data"]
        Key["Secret key"]
        Pending["Pending invitations"]
    end

    Store --> LedgerData
    Store --> DeviceData
```

`LedgerStore` loads and saves ledgers as `LedgerDoc`.
Ledger metadata supports fast listing without hydrating Automerge bytes.
Device-local storage covers pending invitations,
and the secret key.
Every backend exposes the same typed operations: create an invitation with a backend-generated token, list invitations, and atomically consume one invitation.
There is no arbitrary key/value metadata API or fallback storage.

`save_ledger` takes a mutable document.
A store may merge remote changes back into that document before returning,
so the caller must treat the document as the authoritative merged state after a successful save.

Every successful `save_ledger` emits `ServiceEvent::LedgerUpdated`,
regardless of whether the write came from a local operation, remote sync, or join.
`subscribe()` returns a broadcast receiver for those events.

`get_secret_key` returns `StorageError::Unauthorized` for stores that cannot expose raw key material.

Modules:
`store` defines the trait and result alias.
`store_server` provides the MPSC actor (native targets only).
`path` provides native application data-directory and daemon socket-path resolution.
`UnbillPath` and `UNBILL_PATH` preserve the platform defaults and the
`UNBILL_DATA_DIR` and `UNBILL_SOCKET` environment overrides.
SQLite is the persistent backend; the memory backend supports tests.

`LedgerDoc` and `ops` live in `unbill-model`.
Device services and store backends use the persistence interface; native
application entry points also use the shared path helpers.
The `LedgerStore` trait references `LedgerDoc` from `unbill-model`.

Store implementations live in separate crates.
Store implementations test the shared contract in their own crates.

## StoreServer

`StoreServer` serializes all store access through an MPSC channel.
A single background tokio task owns the raw `dyn LedgerStore`
and processes commands sequentially.
`StoreServer` does NOT implement `LedgerStore` —
no component other than the internal consumer ever holds a raw store reference.
The type system enforces this: functions that need store access
take `&StoreServer`, not `&dyn LedgerStore`.

Individual operations (list, load, save) and compound operations
(asym_sync, create_invitation, consume_invitation, add_device_to_ledger,
merge_and_save_ledger, persist_joined_ledger, collect_peers)
are all public methods on `StoreServer`.
Compound operations execute as single MPSC commands,
preventing interleaving within that actor. SQLite additionally merges and persists each document atomically across its internal connections.
On desktop, opening a SQLite Store acquires the data-directory ownership lock;
mobile targets skip that lock. The Store retains ownership while database operations finish.

Invitations expire 24 hours after creation.
The expiry calculation has a local Clippy arithmetic allowance based on the assumption
that the system clock is far below the `i64` millisecond limit of about 292 million years.

`merge_and_save_ledger` handles the sync session save phase:
it atomically loads the current stored version,
merges the synced document via `LedgerDoc::merge`,
and saves the combined result.
This prevents concurrent operations from overwriting each other.

### Concurrency guarantees

All store mutations are serialized through the single MPSC consumer.
Compound operations are serialized within one actor. Cross-process guarantees belong to backend transactions;
multiple trait calls are not a database transaction. Invitation consumption remains committed if later join handling fails.

Read-only sequences that span multiple MPSC commands
(e.g. `collect_peers` listing then loading each ledger,
or the sync session hello phase checking authorization per ledger)
are individually serialized but not batch-atomic.
This is acceptable because the results are used for best-effort discovery or gating
and self-heal on the next cycle.
The current system has no device deauthorization,
so the authorization check in the sync hello phase cannot go stale
between the check and the subsequent doc load.

Concurrent `trigger_peer_sync` calls for the same peer are safe:
both sync sessions `merge_and_save_ledger` at the end,
and automerge merge is commutative and idempotent.

### Error handling

Invitation creation returns `StorageError::Io` if token generation fails.
No invitation is persisted or invalidation event emitted for that failed operation.

`StorageError::ChannelClosed` is the discriminable variant
for StoreServer actor communication failures
(MPSC send or oneshot receive failing because the consumer task stopped).
Dropped reply sends (caller cancelled before receiving the result)
are logged at `warn` level.
Event forwarding survives absent subscribers and requests a complete refresh through the actor after broadcast lag.
Save errors preserve the caller document even if actor communication fails.

LedgerStore and StoreServer expose set_ledger_archived(LedgerId, bool). LedgerMeta reports the local archive flag, while list_ledgers retains both active and archived records so synchronization and explicit queries continue to include them. Ordinary metadata persistence ignores this convenience field.
