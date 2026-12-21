//! `fastfile`: secure file transfer over the local network, from the terminal.

mod commands;
mod ui;

use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "fastfile", version, about = "Secure, fast file transfer over your local network")]
struct Cli {
    /// Name shown to other devices (default: the computer's name)
    #[arg(long, short, global = true)]
    alias: Option<String>,

    /// Where the identity and trusted devices are stored (default: $FASTFILE_HOME or ~/.fastfile)
    #[arg(long, global = true, value_name = "DIR")]
    home: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Announce this device and wait for incoming files
    Receive {
        /// Where received files go (default: ~/Downloads/FastFile)
        #[arg(long, short, value_name = "DIR")]
        dir: Option<PathBuf>,
        /// Accept transfers from trusted devices without asking
        #[arg(long)]
        auto_accept: bool,
        /// Show a QR code that a phone can scan to pair without comparing codes
        #[arg(long)]
        qr: bool,
    },
    /// Pair with a device using the link from its QR code (fastfile://pair?…)
    Pair { link: String },
    /// Send files and folders, a text message, or both
    #[command(arg_required_else_help = true)]
    Send {
        files: Vec<PathBuf>,
        /// A text message to send (a link, a note); `-` reads it from standard input
        #[arg(long)]
        text: Option<String>,
        /// Device name, fingerprint prefix, or host:port (default: pick from a list)
        #[arg(long, short)]
        to: Option<String>,
    },
    /// List devices on the network
    Devices {
        #[arg(long, default_value_t = 3)]
        seconds: u64,
    },
    /// List or remove paired devices
    Trust {
        #[command(subcommand)]
        action: Option<TrustAction>,
    },
    /// Show this device's fingerprint
    Whoami,
}

#[derive(Debug, Subcommand)]
enum TrustAction {
    List,
    /// Forget a device (full fingerprint or a unique prefix)
    Remove {
        fingerprint: String,
    },
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    let options = commands::Options { alias: cli.alias, home: cli.home };
    let result = match cli.command {
        Command::Receive { dir, auto_accept, qr } => commands::receive(options, dir, auto_accept, qr).await,
        Command::Pair { link } => commands::pair(options, &link).await,
        Command::Send { files, text, to } => commands::send(options, files, text, to).await,
        Command::Devices { seconds } => commands::devices(options, seconds).await,
        Command::Trust { action: None | Some(TrustAction::List) } => commands::trust_list(options).await,
        Command::Trust { action: Some(TrustAction::Remove { fingerprint }) } => {
            commands::trust_remove(options, &fingerprint).await
        }
        Command::Whoami => commands::whoami(options).await,
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            ui::print_error(&error);
            std::process::ExitCode::FAILURE
        }
    }
}
