---
core.name: UI Components
core.desc: The pure Leptos component crate shared by Unbill frontends.
core.category:
  - core.concept
core.belongs:
  - frontend-ui
  - workspace-layout
core.refines:
  - ui-shared-model
---

`unbill-ui-components` contains reusable pure Leptos components.
It imports no Tauri or HTTP transport. It uses `unbill-model` input validation
to apply the same Garde limits and messages as the service layer.

Operations that touch external state are callback props.
The caller wires those callbacks to Tauri, HTTP, mocks, or tests.
Components own only local UI state such as expansion,
hover,
validation feedback,
and pending spinners.

Component prop and event data types are plain structs defined in this crate.

The shared license browser reads unbill-license's embedded legal metadata.
It opens on demand from settings and keeps software search and selection local.
Only the selected software's text is rendered. Original documents and canonical
fallback texts remain distinguishable and HTML is rendered as plain text.

The crate exports buttons, icon buttons, list rows, tag pills,
settings navigation items, settings navigation groups,
currency input,
screen frames,
pages,
safe-area containers,
empty columns,
section cards,
field blocks,
modal sheets,
bottom sheets,
status strips,
bill views,
bill editor,
user views,
ledger views,
settlement views,
conflict panels,
QR code display,
and theme picker.

```mermaid
flowchart TB
    Lib["lib.rs"]
    Button["button.rs"]
    Conflict["conflict.rs"]
    Input["input.rs"]
    Layout["layout.rs"]
    Status["status.rs"]
    Progress["progress.rs"]
    Theme["theme.rs"]
    Bill["bill.rs"]
    BillEditor["bill_editor.rs"]
    User["user.rs"]
    Ledger["ledger.rs"]
    Settlement["settlement.rs"]

    Lib --> Button
    Lib --> Conflict
    Lib --> Input
    Lib --> Layout
    Lib --> Status
    Lib --> Progress
    Lib --> Theme
    Lib --> Bill
    Lib --> BillEditor
    Lib --> User
    Lib --> Ledger
    QR["qr.rs"]

    Lib --> QR
    Lib --> Settlement
```

`ScreenFrame` is the outer container for a full-height screen column.
The caller may supply a header fragment with leading, copy, and trailing flex children.
When no header is supplied, no topbar is rendered.
An optional footer prop renders a sticky footer below the scroll content.

`SectionCard` groups form fields or list items under a title,
with only a separator between header and body.
An optional kicker prop renders a small uppercase label above the title.
`EmptyColumn` renders a short centered message without a decorative wrapper.

`Page` wraps children in a top-level page container.
`SafeAreaContainer` wraps children in a safe-area-aware container
for device notch and home-indicator insets.
`Sheet` is a bottom-sheet drawer overlay.
It takes a reactive open signal and a close callback
and animates in and out via CSS transitions on a wrapper element.

`button.rs` also exports `SettingsNavItem` and `SettingsNavGroup`.
`SettingsNavItem` renders a sidebar navigation button with a label and trailing chevron.
`SettingsNavGroup` renders a titled group of navigation items.

`bill_editor.rs` owns the shared bill editor draft model.
Amount and custom share fields use the same arithmetic text input.
Drafts preserve the typed expression while preview and save evaluate it through
the model. Amounts accept signed decimal totals, including zero. Custom weights
use integer terms and must resolve to positive whole numbers.
The save-request builder performs strict amount, description, participant,
and share-weight validation through the shared model rules.
Amount conversion returns a validation error if the cent value overflows.
Local Clippy allowances document collection-derived display indices
and the practical lifetime bound on the toast counter.
The editor requests both sides of a split through an asynchronous calculation callback;
it does not allocate cents locally.
Only results matching the current draft are displayed. Inline errors track
the current input so correcting a rejected expression clears the error.
Amendments use the previous bill ID as the preview seed;
new drafts use a fixed placeholder ID, since saving assigns a fresh bill ID.

`conflict.rs` owns the reusable conflict group panel.
Apps map backend DTOs to display items.
The component stores only selected bill ID and emits the selected bill ID
with the full competing bill ID set on commit.

Toast consumers require a `ToastProvider` ancestor and a browser window.
If the browser cannot schedule automatic dismissal, the toast remains visible.

## Color system and theming

All colors in the component stylesheet are CSS custom properties.
Each app stylesheet defines light and dark palettes grouped as
surface, text, line, and semantic accent variables.

The dark palette uses a blue-tinted slate base.
By default the active palette follows `prefers-color-scheme`.
A three-way theme picker (Light / System / Dark) in the General settings tab
lets the user override the system preference.
The choice is persisted in local storage and applied before the first render.

`theme.rs` owns the theme model, persistence, and picker component.

Pure helpers are unit-tested directly.
Component rendering is covered by consuming frontend crates.

`LedgerFingerprint` displays the backend-provided six-emoji string and
a copy callback. It wraps at symbol boundaries, preserving combined emoji
sequences, and explains matching ledger state without computing any hash.

Bill editor users and draft rows carry the ledger archived flag. New drafts
exclude archived users and select the first active payer. Archived choices are
collapsed; expansion persists while editing share selection and weights.
Amendment seeds preserve archived participants and original share weights.

BluetoothBadge accepts a connected flag and renders blue or muted gray. Its label and the BluetoothLegend use plain language: Blue: connected via Bluetooth. Gray: device seen, not connected. Components only render the supplied state.

The shared OpenAbout component renders about-page content in a native HTML dialog, with modal keyboard focus, Escape dismissal, and focus restoration. Native hosts supply an external-link callback; browsers use normal links. Typography follows the active theme. The brand mark embeds the root unbill-icon.svg, preserving the project logo on a light backing.
