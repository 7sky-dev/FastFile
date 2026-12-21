//! Terminal presentation: colours, progress bars, prompts.

use std::time::Duration;

use console::style;
use fastfile_core::progress::Progress;
use indicatif::{ProgressBar, ProgressStyle};

pub fn bytes(count: u64) -> String {
    indicatif::HumanBytes(count).to_string()
}

pub fn duration(seconds: f64) -> String {
    indicatif::HumanDuration(Duration::from_secs_f64(seconds.max(0.0))).to_string()
}

/// The first line of a text, cut to fit a terminal line.
pub fn preview(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let mut preview: String = line.chars().take(72).collect();
    if preview.len() < text.trim_end().len() {
        preview.push('…');
    }
    preview
}

pub fn ok(message: impl std::fmt::Display) {
    println!("{} {message}", style("✔").green());
}

pub fn info(message: impl std::fmt::Display) {
    println!("{} {message}", style("●").cyan());
}

pub fn wait(message: impl std::fmt::Display) {
    println!("{} {message}", style("…").yellow());
}

pub fn print_error(error: &anyhow::Error) {
    eprintln!("{} {}", style("✖").red(), style(format!("{error:#}")).red());
}

/// Prints the six-digit pairing code prominently.
pub fn pairing_code(sas: &str) {
    println!("\n        {}\n", style(sas).magenta().bold());
}

pub fn progress_bar(total: u64) -> ProgressBar {
    let bar = ProgressBar::new(total);
    bar.set_style(
        ProgressStyle::with_template(
            "  {bar:28.cyan/dim} {percent:>3}%  {bytes}/{total_bytes} · {binary_bytes_per_sec} · {eta} left",
        )
        .expect("valid template")
        .progress_chars("█▉▊▋▌▍▎▏░"),
    );
    bar
}

/// Lazily creates the bar on the first update, then follows the engine's byte count.
pub fn follow(bar: &mut Option<ProgressBar>, progress: &Progress) {
    bar.get_or_insert_with(|| progress_bar(progress.total_bytes)).set_position(progress.transferred_bytes);
}

/// A yes/no question. Runs on a blocking thread, because terminal input is blocking.
/// Without a terminal (piped input, scripts) it reads one line: `y`, `yes`, `t` or `tak`.
pub async fn confirm(question: String) -> bool {
    tokio::task::spawn_blocking(move || {
        if console::user_attended_stderr() {
            return dialoguer::Confirm::new().with_prompt(question).default(false).interact().unwrap_or(false);
        }
        println!("  {question} [y/N]");
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).is_ok()
            && matches!(answer.trim().to_lowercase().as_str(), "y" | "yes" | "t" | "tak")
    })
    .await
    .unwrap_or(false)
}

pub async fn select(question: String, items: Vec<String>) -> Option<usize> {
    tokio::task::spawn_blocking(move || {
        dialoguer::Select::new().with_prompt(question).items(&items).default(0).interact().ok()
    })
    .await
    .ok()
    .flatten()
}

/// A QR code drawn with half-block characters (two modules per character row), with a quiet zone.
pub fn qr_code(text: &str) -> String {
    use qrcode::render::unicode::Dense1x2;
    qrcode::QrCode::new(text.as_bytes()).map_or_else(
        |_| String::new(),
        |code| code.render::<Dense1x2>().dark_color(Dense1x2::Light).light_color(Dense1x2::Dark).build(),
    )
}
