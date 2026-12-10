---
core.name: Memory Store
core.desc: The in-process LedgerStore used by tests.
core.category:
  - core.concept
core.belongs:
  - storage
  - workspace-layout
core.refines:
  - unbill-storage
---

`unbill-store-memory` provides `InMemoryStore` for tests.
It is not intended for production use.

The store holds ledger data, a typed invitation map, and an optional secret key behind a mutex.
It also holds local account records, session digests, and account-to-ledger grants
for permission-aware tests. Account records include password hashes and an
`is_admin` boolean that defaults to false. Password changes preserve the flag
and remove that account's sessions.
All metadata operations use the same typed interface as the SQLite backend.
Invitation consumption removes and returns one entry atomically.
All operations are synchronous under that lock and do no I/O.
Poisoned locks reuse the stored data: mutations replace or remove complete values,
so recovery requires no multi-step state repair.

Saved ledgers pair `LedgerMeta` with serialized document bytes.
The store serializes through `LedgerDoc::save` and deserializes on load,
so tests exercise the same round-trip path as real stores.

Every successful `save_ledger` emits `ServiceEvent::LedgerUpdated`,
matching the contract of production stores.
`subscribe()` returns a real broadcast receiver.

`create_secret_key` is idempotent.
`get_secret_key` is supported,
unlike remote stores that cannot expose raw key material.

The crate tests recovery after lock poisoning and is also exercised by higher-level tests.

Invitation creation generates a fresh token inside the backend; callers cannot resubmit consumed tokens.
Typed metadata mutations emit process-local invalidation events after persistence.

The memory store maintains ledger archive preferences in a separate map. Typed set_ledger_archived requires an existing ledger and emits LedgerUpdated. List results overlay the local flag; normal saves cannot overwrite it.
