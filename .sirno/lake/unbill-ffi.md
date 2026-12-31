---
core.name: UniFFI Console
core.desc: The shared Console API and platform-specific construction surface for foreign-language clients.
core.category:
  - core.concept
core.belongs:
  - workspace-layout
  - rust-bindings
---

`unbill-ffi` lives in `bindings/ffi` and exposes the `unbill` crate's `Console`
to Python and Swift through UniFFI. It owns only foreign records, enums, errors,
callback adapters, and forwarding methods. The shared implementation lives in
`bindings/rust`; native Rust callers have no UniFFI dependency.
Public console naming belongs to the shared Rust interface rather than language-specific aliases.
Exported records, enums, errors, callbacks, and subscriptions use `Console` names
without an `Ffi` prefix. The bridge and generated low-level symbols remain implementation details.
The underlying orchestration remains in `UnbillConsole`.
UniFFI exports the shared amount and share expression parsers and field validators.
Swift uses those Rust functions for the same Garde limits and error text as
the Rust frontends; the bridge contains no separate validation rules.

Construction explicitly selects the deployment topology.
`open_in_process` owns a SQLite-backed device service and its background tasks
in the caller's process. Desktop storage retains exclusive directory ownership.
`open_rpc` connects to an existing daemon using the configured data directory
and optional socket override, without opening storage itself.
Both constructors return the same console operation surface.
The UniFFI surface forwards account registration, login, session resume, logout,
own-password change, account listing, and same-device ledger sharing.
The adapter forwards ledger rename and clone to the native Console API, so
generated Swift and Python clients can use both operations. Cloning returns the
new ledger ID; renaming updates the shared ledger name.
`rename_device` accepts a ledger ID, NodeId, and validated shared name.
Ledger detail lists the local device alongside authorized peers so clients can
rename either; bootstrap continues to list peers only.

In-process construction is available on all supported native platforms.
Daemon construction and RPC dependencies are absent on Android and on iOS device
and Simulator builds. Mac Catalyst remains a desktop target.
Unsupported constructors are omitted at compilation rather than represented by
runtime-error stubs.

Generated bindings and headers belong to the target library that supplied their
UniFFI metadata. Apple builds select matching Swift source and headers for each
XCFramework variant. Compile checks require in-process construction on iOS and
reject daemon construction there; desktop variants accept both constructors.

observe_ble exposes the Console BLE watch subscription through a typed ConsoleBleObserver callback. It delivers the initial snapshot and changed snapshots on the Console runtime. The returned ConsoleSubscription cancels delivery explicitly or on drop. BLE DTOs preserve state, phases, transport path and optional verified node identity.

ConsoleBleSnapshot includes discovered_node_ids as a separate list of known identities matched by advertising hints. The field does not populate or alter verified_node_id. Foreign clients can render discovery and connected state separately using the same subscription.
