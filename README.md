# Unbill

<!-- Compiled from unbill-docs. Update the Sirno lake first, then refresh this artifact. -->

<p align="center">
  <img src="unbill-icon.svg" width="128" alt="Unbill logo">
</p>

<p align="center">
  <strong>Offline-first bill splitting for small trusted groups.</strong>
</p>

<p align="center">
  <a href="https://github.com/unbill-project/unbill/actions/workflows/ci.yml"><img src="https://github.com/unbill-project/unbill/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/unbill-project/unbill/releases/latest"><img src="https://img.shields.io/github/v/release/unbill-project/unbill" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT%2FApache--2.0-blue" alt="License"></a>
</p>

______________________________________________________________________

<!-- sirno:witness:unbill:begin -->

Unbill keeps shared expense ledgers on member devices and syncs them peer-to-peer.
There is no hosted source of truth,
hosted account system,
or telemetry surface.
The app records who paid and who owes whom.
It does not move money.

Unbill is meant for households, trips, couples,
and other small groups that already trust each other.
It is not a payment network,
bank integration layer,
general accounting package,
or product for hostile or anonymous groups.

<!-- sirno:witness:unbill:end -->

### Why Unbill

- **Your data stays on your devices.** Ledgers sync directly between group members — no cloud account required.
- **Works offline.** Record expenses without a network. Changes merge automatically when devices reconnect.
- **Runs everywhere.** Desktop app, a native Apple app for iPhone/iPad/Mac, CLI, TUI, Android, and a self-hosted relay server.
- **Open source.** Dual-licensed MIT / Apache-2.0. Inspect, build, and modify freely.

## Install

<!-- sirno:witness:distribution-and-release:begin -->

See **[INSTALL.md](INSTALL.md)** for full per-platform instructions
(macOS, Linux, Windows, iOS, Android, Docker).

Quick examples:

```sh
# macOS — Homebrew
brew install --cask unbill-project/tap/unbill        # desktop app
brew install unbill-project/tap/unbill-cli           # CLI

# Linux — AUR (Arch)
yay -S unbill-cli-bin unbill-tui-bin unbill-daemon-bin

# Nix (any platform)
cachix use unbill
nix profile install github:unbill-project/unbill#unbill-tauri

# Docker (server)
docker pull ghcr.io/unbill-project/unbill-server:latest
```

**iPhone / iPad (iOS 17+):** install [AltStore Classic](https://altstore.io),
add the [Unbill source](https://raw.githubusercontent.com/unbill-project/unbill/main/altstore-source.json),
then install **Unbill**. See the [iOS installation steps](INSTALL.md#ios)
for setup and app refresh instructions.

Prebuilt binaries for all platforms are attached to each
[GitHub release](https://github.com/unbill-project/unbill/releases/latest).

On first launch, register a device-local account. Existing databases upgrade
with the ordinary `admin` account and password `admin`; change that password
after logging in.

<!-- sirno:witness:distribution-and-release:end -->

## How It Works

```mermaid
flowchart LR
    subgraph Consoles["Consoles"]
        CLI["CLI"]
        TUI["TUI"]
        Native["Desktop app"]
        Remote["Web UI"]
    end

    Asym["Asymmetric channel"]

    subgraph Device["Device"]
        DeviceSvc["UnbillDevice"]
        Store["LedgerStore"]
        DeviceSvc --> Store
    end

    Sym["Symmetric channel"]
    Peer["Peer device"]

    Consoles --> Asym
    Asym --> DeviceSvc
    DeviceSvc --> Sym
    Sym <--> Peer
```

Consoles (CLI, TUI, desktop app, the native Apple app, web UI) send requests through an asymmetric channel to the local device.
The device persists ledger state in Automerge documents and converges with peers through the symmetric channel.

## Development

### Build and run

Use Rust stable.

```sh
cargo fetch --locked
cargo build --workspace
cargo test --workspace --exclude unbill-tauri
```

Run local tools through Cargo:

```sh
cargo run -p unbill-daemon
cargo run -p unbill-cli -- --help
cargo run -p unbill-tui -- --help
```

Build the desktop shell after installing
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/):

```sh
cargo tauri build --manifest-path crates/unbill-tauri/Cargo.toml
```

Build the native Apple app (requires Xcode):

```sh
cd apps/unbill-apple
devenv shell -- ./build-rust.sh       # build the Rust core into UnbillCore.xcframework
nix run nixpkgs#xcodegen -- generate  # generate the Xcode project
```

Then open `apps/unbill-apple/unbill.xcodeproj` in Xcode and Run
(iOS Simulator, a real device, or My Mac via Mac Catalyst).

For stable macOS releases, see the [Developer ID signing and notarization guide](.github/release/README.md).

Build the server container locally:

```sh
docker build -t unbill-server:local .
docker run --rm -p 8080:80 unbill-server:local
```

### Repository shape

<!-- sirno:witness:workspace-layout:begin -->

Unbill is a Rust workspace built from focused crates and thin applications.

| Path | Role |
|------|------|
| `crates/unbill-model` | Domain data types |
| `crates/unbill-storage` | Store traits, actor, and application paths |
| `crates/unbill-store-sqlite`, `crates/unbill-store-memory` | Store backends |
| `crates/unbill-device` | Device role |
| `crates/unbill-console` | Console-side service projection |
| `crates/unbill-symmetric-channel` | Device-to-device Iroh sync and join |
| `crates/unbill-asymmetric-channel` | Device-to-console transports |
| `crates/unbill-tauri`, `crates/unbill-ui-components` | Desktop and web UI |
| [`bindings/rust`](bindings/rust/README.md) | Native `unbill` Rust package and shared Console API |
| `bindings/ffi` | UniFFI adapter for Swift and Python |
| [`bindings/python`](bindings/python/README.md) | Installable Python bindings and native library |
| `crates/unbill-license` | Compiled Rust dependency licenses and attribution notices |
| `crates/unbill-about` | Shared About content, acknowledgements, and project links for every frontend |
| `apps/` | CLI, TUI, daemon, server, native UI, remote UI |
| `apps/unbill-apple` | Native SwiftUI app (iPhone, iPad, Mac Catalyst) |

<!-- sirno:witness:workspace-layout:end -->

### Design source

<!-- sirno:witness:compiled-markdown-artifacts:begin -->

The project design lives in [unbill-docs](unbill-docs).
Read [unbill-docs/introduction.md](unbill-docs/introduction.md) first.

<!-- sirno:witness:compiled-markdown-artifacts:end -->

## License

Unbill is licensed under either Apache-2.0 or MIT, at your option.
See [LICENSE](LICENSE),
[LICENSE-APACHE](LICENSE-APACHE),
and [LICENSE-MIT](LICENSE-MIT).

## Device runtime profiling

Run direct UnbillDevice workloads and inspect timing, queueing, CPU and memory
reports with the [device profiling suite](tools/device-profile/README.md).
