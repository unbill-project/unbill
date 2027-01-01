---
core.name: Unbill CLI
core.desc: The thin command-line frontend for scripting, dogfooding, and e2e verification.
core.category:
  - core.concept
core.belongs:
  - applications
core.refines:
  - device-console-split
---

`unbill-cli` is a terminal frontend for scripting,
dogfooding,
and end-to-end verification.
It is a thin client.
It connects to a running `unbill-daemon` over the local socket and forwards commands over RPC.

The surface covers device initialization and display,
account registration, login, logout, switching by login, password change,
and local ledger sharing,
ledger create, list, show, invite (with terminal QR code), join, and devices,
bill add, list, amend, and conflicts,
user create, add, list, archive, and restore,
one-shot peer sync (sync status is stubbed for a future milestone),
and settlement for one user across every ledger where that user appears.

The CLI owns parsing, formatting, and exit codes only.
Storage, validation, sync, and settlement stay in `unbill-console`,
reached through the daemon.
IDs and node identities remain opaque strings until parsed by the CLI or core types.
`--json` is the stable machine-readable surface for scripts and end-to-end tests.

`device ble` reads the connected daemon's BLE state and observed peer phases;
`--json device ble` exports the typed snapshot. BLE starts automatically on
supported platforms. Observations do not prove current
proximity or grant ledger access.

Invalid IDs,
invalid amounts,
and invalid node IDs fail before service calls.
Bill add and amend accept signed decimal amounts and addition or subtraction
expressions through the same model parser and Garde bounds as the graphical editors.
Strict Clippy exceptions stay local to character-boundary truncation and bounded display numbering.
Service errors surface as non-zero exits with human-readable stderr.
Invitation QR encoding errors also propagate to stderr and a non-zero exit; the URL is printed first.
Commands fail clearly when the daemon socket cannot be reached.

`licenses` lists the embedded Rust workspace legal catalog without opening a
data directory or contacting the daemon. A software name prints that package's
license texts and original notices; `--all` prints the complete catalog.
`--json` returns a dictionary of full records, optionally limited to one software
name. Unknown software names fail clearly. The catalog covers all workspace
features and platforms, not just the CLI's linked dependencies.
`licenses unbill` displays the project's own original license texts.

Implementation:
`main.rs` parses with Clap,
connects through `RpcAsymChannel` at the socket under `UNBILL_PATH`,
creates `UnbillConsole`,
and dispatches to `commands.rs`.
`commands.rs` maps arguments to typed service inputs.
`output.rs` owns human-readable and JSON output shapes.

End-to-end tests run the real binary against isolated temporary data directories.
Each environment runs the real SQLite-backed device, RPC service, and peer
listener on a dedicated runtime thread in the test process. Startup is bounded
and the harness returns only after the isolated socket answers an RPC request
with the device ID. Teardown stops and joins the daemon before removing its
temporary directory. This exercises the CLI executable and real transports,
not startup of the standalone daemon executable.
The suite covers JSON output, repeated CLI processes over the same ledger,
join, and one-shot peer sync.

Ledger show includes the console-generated emoji fingerprint beneath the ledger
name and exposes it as emoji_fingerprint in JSON output.

Joining requires `--label`, the joining device's shared name in that ledger.
The ledger devices command includes each device's shared label in text and JSON.
`ledger rename-device <ledger-id> <node-id> <name>` changes one authorized
device's shared name in that ledger through the console service.

Ledger-scoped user archive and restore commands change shared user metadata.
User JSON includes archived, and text listings mark archived memberships.

`--version` prints the CLI version and UTC build timestamp without connecting to
the daemon. Device show displays independent client and daemon build information,
including both records in JSON; unavailable daemon metadata is reported as unavailable.

ledger list defaults to active ledgers; --archived lists only archived ledgers and --all lists both, with the archived flag in JSON and an archived marker in text. ledger archive <ledger_id> and ledger restore <ledger_id> change the device-local preference without changing the document or synchronization.

The offline about command displays the shared project story, acknowledgements, and links. With --json it emits the original structured content. Neither mode creates a data directory nor connects to a daemon.
