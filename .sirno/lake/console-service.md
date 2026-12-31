---
core.name: Console Service
core.desc: The UnbillConsole orchestration and projection cache.
core.category:
  - core.concept
core.belongs:
  - unbill-console
core.refines:
  - unbill-console
---

The console service is the public orchestration API for shells.
It creates, loads, and mutates ledgers through the asymmetric channel.
It projects in-memory `LedgerDoc` values for bill and user queries.
It creates invitations,
consumes join flows,
coordinates sync,
computes settlement,
detects conflicts,
and surfaces service events.

`ledger_emojis` returns the current projected ledger state's emoji fingerprint
for a ledger ID. It calculates the state hash internally and returns a string;
shells do not supply or encode hash bytes. This query uses the normal document
cache and cold-cache sync path and returns ledger-not-found for unknown IDs.

`calculate_bill_split` synchronously calculates payer and payee amounts together
without reading or changing a ledger.
The same calculation serves saved bills and unsaved drafts.
Callers supply the total in cents, both lists of positive share weights,
and a bill ID used as the rounding seed.
The method validates the numerical inputs required by the verified splitter,
delegates to `settlement::calculate_bill_split`,
and returns either both allocations or a validation error.
Preview and submission accept signed totals including zero. The split API
allows magnitudes through `i32::MAX` cents. Bill editors and submission enforce
the ledger limit of 2,000,000,000 cents in either direction. Saving requires
a description and valid payer and payee shares.
It does not validate ledger membership or bill descriptions.
Repeated calls with the same inputs return the same allocations.
An unsaved draft's rounding seed must remain stable while editing;
its allocation matches a saved bill only when that bill uses the same seed.
The current save operation generates a fresh bill ID.

```mermaid
flowchart LR
    Shell["Shell or UI"]
    Service["UnbillConsole"]
    Asym["AsymChannel"]
    Doc["LedgerDoc cache"]
    Settlement["settlement"]
    Conflict["conflict"]
    Events["ServiceEvent broadcast"]

    Shell --> Service
    Service --> Asym
    Service --> Doc
    Service --> Settlement
    Service --> Conflict
    Service --> Events
```

Opening the service is async.
It primes a mutex-protected map of `LedgerId` to `LedgerDoc`
by syncing every known ledger once.
It then starts an event bridge task that re-syncs the affected ledger
whenever the channel reports `LedgerUpdated`
and re-emits `ServiceEvent::LedgerUpdated` on the console's own broadcast sender
so that subscribing shells and UIs receive the notification.

Most public methods take the target document out of the cache,
perform one typed mutation or query,
sync the document back to the device when mutated,
and return the document to the cache.
Read-only operations also take and put the document so cache ownership stays explicit.
For native bootstrap, `ledger_overviews` checks the current account's ledger list once,
then projects users, effective bills, and devices from each authorized cached document.
`ledger_detail_snapshot` checks the target ledger once and derives the overview,
conflicts, settlement, and fingerprint from one document read. A cold cache still
syncs the document from the device; later requests recheck grants.
Overview and detail projections calculate effective bills from the first
hydrated ledger instead of hydrating the document again.

Mutations obtain their timestamp before taking a document from the cache,
then reuse that timestamp when updating ledger metadata.
A system clock error is returned before the mutation starts.

Shells receive user-facing results and events.
They do not receive direct persistence or raw Automerge handles.

`set_device_label` requires a ledger ID, NodeId, and validated `DeviceLabel`.
It updates that ledger document, syncs it back, and preserves the document cache
on a missing-device error. Device listings return their shared names directly.

`set_user_archived` changes an existing user in a ledger document, syncs it,
updates ledger metadata, and emits LedgerUpdated. Missing-user errors preserve
the document cache. Ledger queries include both active and archived users.

set_ledger_archived forwards a typed device-local preference mutation through the asymmetric channel. It does not mutate the cached ledger document or fingerprint. list_ledgers includes archived ledgers; shells choose their visible grouping. Archived documents remain eligible for synchronization and explicit ledger queries.
