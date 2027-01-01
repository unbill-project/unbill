---
core.desc: The shared screens, flows, and cross-screen behavior for Unbill frontends.
core.name: UI Shared Model
core.category:
  - core.concept
core.belongs:
  - frontend-ui
  - applications
core.refines:
  - device-console-split
---

The shared UI model applies to the native desktop UI and the TUI.
The same screen model also shapes the remote browser UI.
Implementations differ by input method and rendering technology.

The main route is ledgers, bills, and detail.
Settings opens as an overlay from ledgers or bills.
Compact mode shows one screen at a time.
Ranger mode shows ledgers, bills, and detail in adjacent columns.
Selection is page state and does not mutate shared data.

```mermaid
flowchart LR
    Ledgers["Ledgers"]
    Bills["Bills"]
    Detail["Detail"]
    Settings["Settings popup"]

    Ledgers --> Bills
    Ledgers --> Settings
    Bills --> Detail
    Bills --> Settings
```

The ledgers screen is the app entry point.
It lists ledgers on the current device and provides create-ledger.
Each ledger row shows the ledger name,
user display names with currency,
and latest bill timestamp or a placeholder when no bills exist.
When a ledger has more than three users the meta line shows the first three names
followed by a count of the remaining users.
Ledgers are sorted by latest bill timestamp descending,
with empty ledgers after active ledgers and name order as tie-breaker.
Selecting a ledger changes page context only.

The bills screen shows effective bills, amendment conflict groups, and settlement.
Conflict groups render before settlement.
Each group exposes all effective competing bills so the operator can compare them.
Resolving a conflict is two steps:
choose the bill version to keep,
then commit that choice for the group.
The commit creates a merge amendment that preserves selected bill fields
and supersedes every competing effective bill.

Settlement is shown inline under the bill list as minimum transfers to clear balances.
Bill editing opens from selected bill context.
Ledger settings opens with the current ledger preselected.
Back from bills clears the active ledger selection.

The detail screen handles new-bill and amend flows.
It sends complete bill-save commands through the boundary.
It owns local form behavior only:
amount parsing,
share preview,
share mode handling,
raw draft input,
and save-time validation feedback.
New and amended bills accept signed amounts. A zero total can cancel the
financial effect of an incorrect bill while preserving its history. A negative
total reverses the flow of money without changing participant roles.
All frontends use the model's Garde-backed field validators for numerical and
length limits. Amounts support addition and subtraction with decimal terms.
Web, terminal, and Apple editors share the parser and its error messages.
New bills seed from active ledger users with equal shares; archived users remain available for explicit selection.
Amend mode seeds from the selected bill and preserves its effective participant set.
Payers and payees use positive integer share weights with live per-participant amount preview.

The settings popup has Device Settings and Ledger Settings tabs.
Opening from device controls activates Device Settings.
Opening from a ledger activates Ledger Settings and preselects that ledger.
The popup always allows switching tabs.
Compact mode uses a full-screen overlay.
Ranger mode floats above the columns.

Device Settings owns local-only device concerns:
device ID display,
known peer devices,
peer sync actions,
and join-ledger actions.
Join accepts an inbound `unbill://join/...` URL.
Clipboard prefill is only a convenience;
manual invitation entry must remain available when clipboard access fails.

Ledger Settings owns ledger-scoped users and invitations.
It provides a ledger selector,
renders users and all authorized devices, including the local device, for the selected ledger,
offers sync actions for those peers,
and offers a shared rename action for each authorized device,
adds users from all users known on this device or by creating a new named user,
and keeps generated invitation URLs in popup state.

Frontends render backend DTOs and send complete commands.
Conflict detection, settlement, projection, and persistence are backend responsibilities.
Dates render in the viewer's local calendar as zero-padded year, month, day, hour, and minute.
Status, busy, and error feedback are shared across the shell.
Mutating actions refresh bootstrap state,
and ledger-scoped actions refresh selected ledger detail when that detail could have changed.

Ledger Settings displays the selected ledger name followed by its six-emoji
fingerprint, a copy action, and the explanation: Matching fingerprints suggest these
devices have the same ledger state. Symbols wrap without truncation. Fingerprints
come from UnbillConsole::ledger_emojis through ledger-detail DTOs and refresh
with ledger updates and sync. Apple exposes the same information in a Ledger
Settings sheet; the terminal UI provides a copy shortcut. CLI ledger show includes
the fingerprint in both human-readable and JSON output.

User lists and bill participant selectors group archived users under a
collapsed Archived section. Users can archive and restore ledger members.
New bill defaults exclude archived users, including the default payer.
Archived users remain available through explicit selection.
Amending a bill preserves its existing participants, including archived users.

Device Settings displays client version and UTC build timestamp separately from the connected daemon or server build. Service query failures show version information as unavailable.

Version information appears as a compact footer at the bottom of settings, after the settings controls.

GUI settings provide an Open Source Licenses entry. The browser supports software
search, shows Unbill first, and displays version, license expression, repository,
source location, and selectable original license and attribution texts.
It reads the compiled workspace catalog locally, without a device service call.

Active ledgers appear in the main list; a collapsed Archived group opens ledger details without row-level Restore buttons. Ledger Settings offers Archive Ledger and Restore Ledger. Archiving hides a ledger locally while retaining data and synchronization. Archiving an open ledger clears its detail and bill editor selection. Browser archiving uses server state, and clients sharing a desktop daemon receive the same preference through update notifications.

Ledger list rows only open ledger details; restoration belongs in Ledger Settings. Explicitly opened archived ledgers remain selected across refreshes.

Device rows use gray for a device observed over Bluetooth and blue for a verified Bluetooth connection, with blue taking precedence. A legend below the device list says Blue: connected via Bluetooth. Gray: device seen, not connected. UI text avoids transport and authentication terminology. Discovery records do not guarantee current proximity. Subscription updates do not reload ledgers.

About is an on-demand settings or help destination. Its shared project story, acknowledgements, and repository links are owned by about-page; each frontend renders the same bundled content in its native idiom. It does not interrupt ledger workflows.
