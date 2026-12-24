use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

use encollab_client::{serve_managed_web_ui, ClientEngine};

#[derive(Parser)]
#[command(name = "encollab-client", about = "Local E2EE collaboration daemon, Web UI, and Git Smart HTTP bridge")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Register a new user via OPRF invite code (no server CA file required; passphrase optional).
    Register {
        #[arg(long, default_value = "./data/client")]
        data_dir: PathBuf,
        #[arg(long, env = "ENCOLLAB_SERVER_URL")]
        server_url: String,
        #[arg(long, env = "ENCOLLAB_CA_CERT_FILE")]
        ca_cert_file: Option<PathBuf>,
        #[arg(long)]
        invite_code: String,
        #[arg(long)]
        display_name: String,
        /// Optional local keystore passphrase (omit or leave empty to keep unlocked).
        #[arg(long, env = "ENCOLLAB_PASSPHRASE")]
        passphrase: Option<String>,
    },
    /// Serve the local Web UI + Git Smart HTTP bridge (supports browser onboarding & unlock).
    Serve {
        #[arg(long, default_value = "./data/client")]
        data_dir: PathBuf,
        #[arg(long, env = "ENCOLLAB_PASSPHRASE")]
        passphrase: Option<String>,
        #[arg(long, env = "ENCOLLAB_SERVER_URL")]
        server_url: Option<String>,
        #[arg(long, env = "ENCOLLAB_CA_CERT_FILE")]
        ca_cert_file: Option<PathBuf>,
        /// Optional external web/ directory for hot-reloading HTML/CSS/JS without rebuilding Rust.
        #[arg(long, env = "ENCOLLAB_WEB_DIR")]
        web_dir: Option<PathBuf>,
        #[arg(long, default_value = "127.0.0.1:8080")]
        bind: SocketAddr,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Register {
            data_dir,
            server_url,
            ca_cert_file,
            invite_code,
            display_name,
            passphrase,
        } => {
            let ca_pem = match ca_cert_file {
                Some(p) => Some(std::fs::read_to_string(&p)?),
                None => None,
            };
            let pass = passphrase.unwrap_or_default();
            let (engine, paper_phrase) = ClientEngine::register_with_invite_opt_ca(
                &data_dir,
                &server_url,
                ca_pem.as_deref(),
                &invite_code,
                &display_name,
                &pass,
            )
            .await?;
            println!("Registered successfully!");
            println!("  UserID:    {}", engine.user_id());
            println!("  DeviceID:  {}", engine.device_id());
            println!("  Role:      {:?}", engine.server_role());
            println!("\nIMPORTANT — Write down your 24-word Backup Paper Key (shown ONCE):");
            println!("  {}", paper_phrase);
        }
        Commands::Serve {
            data_dir,
            passphrase,
            server_url,
            ca_cert_file,
            web_dir,
            bind,
        } => {
            let ca_pem = match ca_cert_file {
                Some(p) if p.exists() => Some(std::fs::read_to_string(p)?),
                _ => None,
            };
            serve_managed_web_ui(data_dir, bind, server_url, ca_pem, passphrase, web_dir).await?;
        }
    }
    Ok(())
}
