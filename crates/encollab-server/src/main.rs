use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use tracing_subscriber::EnvFilter;

use encollab_crypto::ServerRole;
use encollab_server::{spawn_server_on, ServerStore};

#[derive(Parser)]
#[command(
    name = "encollab-server",
    version = env!("CARGO_PKG_VERSION"),
    about = "Zero-knowledge PQ-hybrid E2EE collaboration server"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the PQ-hybrid TLS 1.3 + mTLS server.
    Serve {
        #[arg(long, default_value = "./data/server")]
        data_dir: PathBuf,
        /// Listen address. Repeat or comma-separate to bind more than one socket,
        /// for example `--bind 0.0.0.0:443,[::]:443`. Unspecified addresses also
        /// listen on the other IP family.
        #[arg(long, value_delimiter = ',', default_value = "[::]:8443")]
        bind: Vec<SocketAddr>,
        #[arg(long, value_delimiter = ',', default_value = "localhost,127.0.0.1")]
        dns_names: Vec<String>,
    },
    /// Root administrative CLI (manages OPRF invites without persisting plaintext).
    Admin {
        #[arg(long, default_value = "./data/server")]
        data_dir: PathBuf,
        #[command(subcommand)]
        action: AdminCommands,
    },
}

#[derive(Subcommand)]
enum AdminCommands {
    /// Report disk usage, logical charges, quotas and available bytes.
    Storage,
    /// Set a user or team quota, in bytes. Zero removes the quota.
    Quota { space: String, bytes: u64 },
    /// Configure pack retention and the low disk space warning.
    StoragePolicy {
        #[arg(long)]
        grace_days: Option<u32>,
        #[arg(long)]
        warn_bytes: Option<u64>,
    },
    /// Preview collection of unused Git packs. Specify --apply to reclaim space.
    StorageCleanup {
        #[arg(long)]
        apply: bool,
    },
    /// Preview database compaction. --apply runs VACUUM and may need twice the database size free.
    StorageCompact {
        #[arg(long)]
        apply: bool,
    },
    /// Generate a new OPRF-backed invite code (plaintext printed once and discarded).
    InviteCreate {
        #[arg(long, value_enum, default_value = "ordinary")]
        role: CliRole,
        #[arg(long, default_value_t = 1)]
        uses: u32,
        #[arg(long)]
        expires_hours: Option<u64>,
    },
    /// List invite records (never contains plaintext codes).
    InviteList,
    /// Disable one invite by ID or all active invites.
    InviteDisable {
        #[arg(long)]
        id: Option<String>,
    },
    /// Permanently delete a single invite by ID.
    InviteDelete {
        #[arg(long)]
        id: String,
    },
    /// Permanently delete all invites past their expiration time.
    InviteDeleteExpired,
    /// Print the Cluster CA certificate PEM for client pinning.
    CaCert,
}

#[derive(Clone, Copy, ValueEnum)]
enum CliRole {
    Ordinary,
    Super,
    Owner,
}

impl From<CliRole> for ServerRole {
    fn from(r: CliRole) -> Self {
        match r {
            CliRole::Ordinary => ServerRole::Ordinary,
            CliRole::Super => ServerRole::Super,
            CliRole::Owner => ServerRole::Owner,
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Serve {
            data_dir,
            bind,
            dns_names,
        } => {
            let store = ServerStore::open(&data_dir, &dns_names)?;
            let maintenance = store.clone();
            tokio::spawn(async move {
                loop {
                    let s = maintenance.clone();
                    if let Err(e) = tokio::task::spawn_blocking(move || s.storage_maintenance())
                        .await
                        .unwrap_or_else(|e| Err(std::io::Error::other(e).into()))
                    {
                        tracing::warn!("storage maintenance failed: {e}");
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                }
            });
            let running = spawn_server_on(&bind, store).await?;
            println!("encollab-server running on https://{}", running.local_addr);
            for addr in &running.listen_addrs {
                println!("  listening on {addr} (TCP HTTP/2 + QUIC/HTTP/3)");
            }
            tokio::signal::ctrl_c().await?;
            running.shutdown();
        }
        Commands::Admin { data_dir, action } => {
            let dns = vec!["localhost".to_string(), "127.0.0.1".to_string()];
            let store = ServerStore::open(&data_dir, &dns)?;
            match action {
                AdminCommands::Storage => println!(
                    "{}",
                    serde_json::to_string_pretty(&store.storage_report()?)?
                ),
                AdminCommands::Quota { space, bytes } => store.set_storage_quota(&space, bytes)?,
                AdminCommands::StoragePolicy {
                    grace_days,
                    warn_bytes,
                } => store.storage_policy(grace_days, warn_bytes)?,
                AdminCommands::StorageCompact { apply } => {
                    println!("{}", store.compact_storage(apply)?)
                }
                AdminCommands::StorageCleanup { apply } => {
                    println!("{}", store.cleanup_packs(apply)?)
                }
                AdminCommands::InviteCreate {
                    role,
                    uses,
                    expires_hours,
                } => {
                    let (invite_id, code) =
                        store.admin_create_invite(role.into(), uses, expires_hours)?;
                    println!("Invite created (plaintext is NOT stored on server):");
                    println!("  ID:   {}", invite_id);
                    println!("  Code: {}", code);
                }
                AdminCommands::InviteList => {
                    for inv in store.admin_list_invites()? {
                        println!(
                            "{}  role={:?}  uses_left={}  disabled={}  expires={:?}",
                            inv.invite_id,
                            inv.target_role,
                            inv.remaining_uses,
                            inv.disabled,
                            inv.expires_at_ms
                        );
                    }
                }
                AdminCommands::InviteDisable { id } => {
                    let n = store.admin_disable_invites(id.as_deref())?;
                    println!("Disabled {} invite(s).", n);
                }
                AdminCommands::InviteDelete { id } => {
                    println!("Deleted {} invite(s).", store.admin_delete_invite(&id)?);
                }
                AdminCommands::InviteDeleteExpired => {
                    println!(
                        "Deleted {} expired invite(s).",
                        store.admin_delete_expired_invites()?
                    );
                }
                AdminCommands::CaCert => {
                    print!("{}", store.ca_cert_pem());
                }
            }
        }
    }
    Ok(())
}
