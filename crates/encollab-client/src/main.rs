#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

use encollab_client::{serve_managed_web_ui, ClientEngine};

#[derive(Parser)]
#[command(
    name = "encollab-client",
    version = env!("CARGO_PKG_VERSION"),
    about = "Local E2EE collaboration daemon, Web UI, and Git Smart HTTP bridge"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Register a new user via OPRF invite code (no server CA file required; passphrase optional).
    Register {
        #[arg(long)]
        data_dir: Option<PathBuf>,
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
        #[arg(long)]
        data_dir: Option<PathBuf>,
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
        /// Do not open a browser after the local UI starts.
        #[arg(long)]
        no_open: bool,
    },
}

fn default_client_data_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".encollab_client")
}

fn resolve_data_dir(data_dir: Option<PathBuf>) -> PathBuf {
    data_dir.unwrap_or_else(default_client_data_dir)
}

fn load_ca_pem(ca_cert_file: Option<PathBuf>) -> anyhow::Result<Option<String>> {
    match ca_cert_file {
        Some(p) if p.exists() => Ok(Some(std::fs::read_to_string(p)?)),
        _ => Ok(None),
    }
}

async fn run_serve(
    data_dir: PathBuf,
    passphrase: Option<String>,
    server_url: Option<String>,
    ca_cert_file: Option<PathBuf>,
    web_dir: Option<PathBuf>,
    bind: SocketAddr,
    no_open: bool,
) -> anyhow::Result<()> {
    let ca_pem = load_ca_pem(ca_cert_file)?;
    serve_managed_web_ui(
        data_dir, bind, server_url, ca_pem, passphrase, web_dir, !no_open,
    )
    .await
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cli = Cli::parse();
    match cli.command {
        None => {
            run_serve(
                default_client_data_dir(),
                None,
                std::env::var("ENCOLLAB_SERVER_URL").ok(),
                std::env::var_os("ENCOLLAB_CA_CERT_FILE").map(PathBuf::from),
                std::env::var_os("ENCOLLAB_WEB_DIR").map(PathBuf::from),
                "127.0.0.1:8080".parse()?,
                false,
            )
            .await?;
        }
        Some(Commands::Register {
            data_dir,
            server_url,
            ca_cert_file,
            invite_code,
            display_name,
            passphrase,
        }) => {
            let data_dir = resolve_data_dir(data_dir);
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
                "127.0.0.1:8080".to_string(),
            )
            .await?;
            println!("Registered successfully!");
            println!("  UserID:    {}", engine.user_id());
            println!("  DeviceID:  {}", engine.device_id());
            println!("  Role:      {:?}", engine.server_role());
            println!("\nIMPORTANT — Write down your 24-word Backup Paper Key (shown ONCE):");
            println!("  {}", paper_phrase);
        }
        Some(Commands::Serve {
            data_dir,
            passphrase,
            server_url,
            ca_cert_file,
            web_dir,
            bind,
            no_open,
        }) => {
            run_serve(
                resolve_data_dir(data_dir),
                passphrase,
                server_url,
                ca_cert_file,
                web_dir,
                bind,
                no_open,
            )
            .await?;
        }
    }
    Ok(())
}
