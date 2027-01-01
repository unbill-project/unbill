// unbill-cli: command-line frontend for UnbillConsole.
// All business logic lives in unbill-console; this file is pure dispatch + I/O.

build_info::build_info!(fn compiled_build_info);

use anyhow::bail;
use clap::Parser;
use unbill_asymmetric_channel::rpc::RpcAsymChannel;
use unbill_console::service::UnbillConsole;
use unbill_storage::UNBILL_PATH;

mod about;
mod commands;
mod licenses;
mod output;

// ---------------------------------------------------------------------------
// CLI argument structure
// ---------------------------------------------------------------------------

#[derive(Parser)]
#[command(name = "unbill", about = "Peer-to-peer bill splitting.", version = build_info::format!("{} (built {})", $.crate_info.version, $.timestamp.format("%Y-%m-%dT%H:%M:%SZ")))]
// sirno:witness:unbill-cli:begin
pub struct Cli {
    /// Output results as JSON (useful for scripting and e2e tests).
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(clap::Subcommand)]
pub enum Command {
    /// Register, log in, switch, or maintain this device's account.
    Account {
        #[command(subcommand)]
        sub: AccountCmd,
    },
    /// Read about Unbill, its contributors, and the project without a daemon.
    About,
    /// View embedded licenses and third-party notices without a daemon.
    Licenses {
        /// Software name to view in full; omit to list available software.
        software: Option<String>,
        /// Print full license texts and notices for every software package.
        #[arg(long, conflicts_with = "software")]
        all: bool,
    },
    /// Initialize this device (generates a key if one does not exist).
    Init,
    /// Show information about this device.
    Device {
        #[command(subcommand)]
        sub: DeviceCmd,
    },
    /// Manage ledgers.
    Ledger {
        #[command(subcommand)]
        sub: LedgerCmd,
    },
    /// Manage bills.
    Bill {
        #[command(subcommand)]
        sub: BillCmd,
    },
    /// Manage users known from local ledgers and users in a ledger.
    User {
        #[command(subcommand)]
        sub: UserCmd,
    },
    /// Sync with peers.
    Sync {
        #[command(subcommand)]
        sub: SyncCmd,
    },
    /// Show net settlement for a user across all ledgers.
    Settlement { user_id: String },
}

#[derive(clap::Subcommand)]
pub enum AccountCmd {
    Register {
        name: String,
        password: String,
    },
    Login {
        name: String,
        password: String,
    },
    Logout,
    Show,
    List,
    ChangePassword {
        old_password: String,
        new_password: String,
    },
}

#[derive(clap::Subcommand)]
pub enum DeviceCmd {
    /// Print this device's ID and data directory.
    Show,
    /// Show the daemon's BLE status and observed peers.
    Ble,
}

#[derive(clap::Subcommand)]
pub enum LedgerCmd {
    /// Give an existing account on this device access to a ledger.
    Share {
        ledger_id: String,
        account_name: String,
    },
    /// Create a new ledger with a name and ISO 4217 currency code (e.g. USD).
    Create {
        name: String,
        currency: String,
    },
    List {
        #[arg(long, conflicts_with = "archived")]
        all: bool,
        #[arg(long)]
        archived: bool,
    },
    /// Change a ledger's shared name.
    Rename {
        ledger_id: String,
        name: String,
    },
    /// Create an independent copy of a ledger.
    Clone {
        ledger_id: String,
    },
    Archive {
        ledger_id: String,
    },
    Restore {
        ledger_id: String,
    },
    Show {
        ledger_id: String,
    },
    /// List all devices authorized to sync this ledger.
    Devices {
        ledger_id: String,
    },
    /// Change a device's shared name in this ledger.
    RenameDevice {
        ledger_id: String,
        node_id: String,
        name: String,
    },
    /// Generate an unbill://join/... URL authorizing a new device to access this ledger.
    Invite {
        ledger_id: String,
    },
    /// Join a ledger using an unbill://join/... URL.
    Join {
        url: String,
        /// This joining device's shared name in the ledger (required).
        #[arg(long)]
        label: String,
    },
}

#[derive(clap::Subcommand)]
pub enum BillCmd {
    /// Add a bill to a ledger.
    Add {
        #[arg(long)]
        ledger_id: String,
        /// User ID of who paid.
        #[arg(long)]
        payer: String,
        /// Signed amount or addition/subtraction expression (e.g. "12.50 - 2").
        #[arg(long, allow_hyphen_values = true)]
        amount: String,
        #[arg(long)]
        description: String,
        /// User IDs in the bill's share list (equal shares). Repeat for each user.
        #[arg(long = "share-user")]
        share_users: Vec<String>,
    },
    /// List all bills in a ledger.
    List {
        #[arg(long)]
        ledger_id: String,
    },
    /// Show amendment conflicts in a ledger.
    Conflicts {
        #[arg(long)]
        ledger_id: String,
    },
    /// Create a new bill that supersedes one or more existing bills.
    Amend {
        #[arg(long)]
        ledger_id: String,
        /// Bill ID(s) being superseded. Repeat for each.
        #[arg(long = "prev")]
        prev: Vec<String>,
        #[arg(long)]
        payer: String,
        /// Signed amount or addition/subtraction expression (e.g. "12.50 - 2").
        #[arg(long, allow_hyphen_values = true)]
        amount: String,
        #[arg(long)]
        description: String,
        /// User IDs in the bill's share list (equal shares). Repeat for each user.
        #[arg(long = "share-user")]
        share_users: Vec<String>,
    },
}

#[derive(clap::Subcommand)]
pub enum UserCmd {
    /// Archive a user in this ledger without changing historical bills.
    Archive {
        #[arg(long)]
        ledger_id: String,
        #[arg(long)]
        user_id: String,
    },
    /// Restore an archived user to new bill defaults.
    Restore {
        #[arg(long)]
        ledger_id: String,
        #[arg(long)]
        user_id: String,
    },
    /// Create a new user and add them to a ledger.
    Create {
        #[arg(long)]
        ledger_id: String,
        display_name: String,
    },
    /// Add an existing user (by ID and name) to a ledger.
    Add {
        #[arg(long)]
        ledger_id: String,
        #[arg(long)]
        user_id: String,
        #[arg(long)]
        name: String,
    },
    /// List users. Without --ledger-id, lists all unique users across every ledger on this device.
    List {
        #[arg(long)]
        ledger_id: Option<String>,
    },
}

#[derive(clap::Subcommand)]
pub enum SyncCmd {
    /// Dial a specific peer by NodeId and sync all shared ledgers.
    Once { peer_node_id: String },
    /// Show sync status.
    Status,
}
// sirno:witness:unbill-cli:end

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

async fn run() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    let json = cli.json;

    if matches!(cli.command, Command::About) {
        return about::write(&mut std::io::stdout().lock(), json);
    }

    // sirno:witness:unbill-license:begin
    if let Command::Licenses { software, all } = &cli.command {
        return licenses::write(
            &mut std::io::stdout().lock(),
            software.as_deref(),
            *all,
            json,
        );
    }
    // sirno:witness:unbill-license:end

    let data_dir = UNBILL_PATH.ensure_data_dir()?;

    let socket = UNBILL_PATH.socket_path()?;
    // sirno:witness:unbill-cli:begin
    let channel = RpcAsymChannel::connect(&socket)
        .await
        .map_err(|e| anyhow::anyhow!("cannot connect to unbill-daemon: {e}"))?;
    let svc = UnbillConsole::open(channel).await;

    if !matches!(&cli.command, Command::Account { .. } | Command::Init)
        && svc.current_account().await.is_err()
    {
        bail!(
            "log in first with `unbill-cli account login <name> <password>` or register an account"
        );
    }

    match cli.command {
        Command::Account { sub } => match sub {
            AccountCmd::Register { name, password } => {
                svc.register_account(&name, &password).await?;
                let _ = svc.login(&name, &password).await?;
                println!("registered and logged in as {name}");
                Ok(())
            }
            AccountCmd::Login { name, password } => {
                let _ = svc.login(&name, &password).await?;
                println!("logged in as {name}");
                Ok(())
            }
            AccountCmd::Logout => {
                svc.logout().await?;
                println!("logged out");
                Ok(())
            }
            AccountCmd::Show => {
                println!("{}", svc.current_account().await?);
                Ok(())
            }
            AccountCmd::List => {
                for name in svc.list_accounts().await? {
                    println!("{name}");
                }
                Ok(())
            }
            AccountCmd::ChangePassword {
                old_password,
                new_password,
            } => {
                svc.change_password(&old_password, &new_password).await?;
                println!("password changed; log in again");
                Ok(())
            }
        },
        Command::About => about::write(&mut std::io::stdout().lock(), json),
        Command::Licenses { software, all } => licenses::write(
            &mut std::io::stdout().lock(),
            software.as_deref(),
            all,
            json,
        ),
        Command::Init => commands::init(&svc, json).await,
        Command::Device { sub } => match sub {
            DeviceCmd::Show => commands::device_show(&svc, &data_dir, json).await,
            DeviceCmd::Ble => commands::device_ble(&svc, json).await,
        },
        Command::Ledger { sub } => match sub {
            LedgerCmd::Share {
                ledger_id,
                account_name,
            } => {
                let id = unbill_console::model::LedgerId::from_string(&ledger_id)
                    .map_err(|e| anyhow::anyhow!("invalid ledger ID: {e}"))?;
                svc.share_ledger(id, &account_name).await?;
                println!("shared with {account_name}");
                Ok(())
            }
            LedgerCmd::Create { name, currency } => {
                commands::ledger_create(&svc, name, currency, json).await
            }
            LedgerCmd::List { all, archived } => {
                commands::ledger_list(&svc, json, all, archived).await
            }
            LedgerCmd::Rename { ledger_id, name } => {
                commands::ledger_rename(&svc, &ledger_id, &name).await
            }
            LedgerCmd::Clone { ledger_id } => commands::ledger_clone(&svc, &ledger_id, json).await,
            LedgerCmd::Archive { ledger_id } => {
                commands::ledger_archive(&svc, &ledger_id, true).await
            }
            LedgerCmd::Restore { ledger_id } => {
                commands::ledger_archive(&svc, &ledger_id, false).await
            }
            LedgerCmd::Show { ledger_id } => commands::ledger_show(&svc, &ledger_id, json).await,
            LedgerCmd::Devices { ledger_id } => {
                commands::ledger_devices(&svc, &ledger_id, json).await
            }
            LedgerCmd::RenameDevice {
                ledger_id,
                node_id,
                name,
            } => commands::ledger_rename_device(&svc, &ledger_id, &node_id, name).await,
            LedgerCmd::Invite { ledger_id } => {
                commands::ledger_invite(&svc, &ledger_id, json).await
            }
            LedgerCmd::Join { url, label } => commands::ledger_join(&svc, url, label).await,
        },
        Command::Bill { sub } => match sub {
            BillCmd::Add {
                ledger_id,
                payer,
                amount,
                description,
                share_users,
            } => {
                commands::bill_add(
                    &svc,
                    &ledger_id,
                    &payer,
                    &amount,
                    description,
                    share_users,
                    json,
                )
                .await
            }
            BillCmd::List { ledger_id } => commands::bill_list(&svc, &ledger_id, json).await,
            BillCmd::Conflicts { ledger_id } => {
                commands::bill_conflicts(&svc, &ledger_id, json).await
            }
            BillCmd::Amend {
                ledger_id,
                prev,
                payer,
                amount,
                description,
                share_users,
            } => {
                commands::bill_amend(
                    &svc,
                    &ledger_id,
                    prev,
                    &payer,
                    &amount,
                    description,
                    share_users,
                    json,
                )
                .await
            }
        },
        Command::User { sub } => match sub {
            UserCmd::Archive { ledger_id, user_id } => {
                commands::user_archive(&svc, &ledger_id, &user_id, true).await
            }
            UserCmd::Restore { ledger_id, user_id } => {
                commands::user_archive(&svc, &ledger_id, &user_id, false).await
            }
            UserCmd::Create {
                ledger_id,
                display_name,
            } => commands::user_create(&svc, &ledger_id, display_name, json).await,
            UserCmd::Add {
                ledger_id,
                user_id,
                name,
            } => commands::ledger_user_add(&svc, &ledger_id, &user_id, name).await,
            UserCmd::List { ledger_id } => match ledger_id {
                Some(ledger_id) => commands::ledger_user_list(&svc, &ledger_id, json).await,
                None => commands::all_user_list(&svc, json).await,
            },
        },
        Command::Sync { sub } => match sub {
            SyncCmd::Once { peer_node_id } => commands::sync_once(&svc, &peer_node_id).await,
            SyncCmd::Status => bail!("sync status is available from M3"),
        },
        Command::Settlement { user_id } => commands::settlement(&svc, &user_id, json).await,
    }
    // sirno:witness:unbill-cli:end
}

#[cfg(test)]
mod tests {
    use clap::{Parser, error::ErrorKind};

    #[test]
    fn add_and_amend_accept_an_amount_starting_with_a_minus() {
        for action in ["add", "amend"] {
            let result = super::Cli::try_parse_from([
                "unbill",
                "bill",
                action,
                "--ledger-id",
                "id",
                "--payer",
                "user",
                "--amount",
                "-12.50+1",
                "--description",
                "Refund",
            ]);
            assert!(result.is_ok(), "{action}");
        }
    }

    #[test]
    fn version_is_available_without_a_daemon() {
        let error = super::Cli::try_parse_from(["unbill", "--version"])
            .err()
            .unwrap();
        assert_eq!(error.kind(), ErrorKind::DisplayVersion);
        let output = error.to_string();
        assert!(output.contains(env!("CARGO_PKG_VERSION")));
        assert!(output.contains("built"));
        assert!(output.contains(
            &unbill_build_info::BuildInfo::from(super::compiled_build_info()).built_at_utc
        ));
    }
}
