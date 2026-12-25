//! Banc server.
//!
//! Reads its configuration, opens its logs, starts the API, the iroh
//! endpoint and the relay, then runs until the shutdown signal.

mod args;

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use anyhow::Context;
use banc_platform::logging::{capture, LogConfig};
use banc_platform::paths::{self, Scope};
use banc_proto::diagnostics::Component;
use banc_proto::direct;
use banc_server::config::Config;
use banc_server::{server, state};

const NAME: &str = env!("CARGO_PKG_NAME");
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // The logs are not necessarily open: the error also goes to
            // standard error, which the service manager reads.
            tracing::error!(name: "stopped_on_error", "stopped on error: {error:#}");
            let _ = writeln!(std::io::stderr(), "{NAME}: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    // `lexopt` repeats the message in the error's cause: keep only the
    // text.
    let command = args::parse(lexopt::Parser::from_env()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let options = match command {
        args::Command::Run(options) => options,
        args::Command::Diagnostics(path) => {
            let config = Config::load(&path)?;
            let report =
                banc_server::diagnostics::export(&config.database_path(), state::system_clock()())?;
            serde_json::to_writer(std::io::stdout().lock(), &report)?;
            return print("\n");
        }
        args::Command::ResetPassword {
            config,
            admin,
            choose,
        } => {
            let config = Config::load(&config)?;
            if choose {
                return choose_password(&config, admin.as_deref());
            }
            let login = banc_server::recovery::reset_password(
                &config.database_path(),
                admin.as_deref(),
                state::system_clock()(),
            )?;
            return print(&format!(
                "Admin:        {}\nNew password: {}\n\n\
                 Keep it in a password manager: it is not shown again.\n\
                 {RESET_EFFECTS}\n\n\
                 To choose your own, sign in with this one, then open Réglages, Connexion,\n\
                 Changer le mot de passe.\n",
                login.name, login.password
            ));
        }
        args::Command::Restore(path) => return restore(&Config::load(&path)?),
        args::Command::CheckUdp(path) => return check_udp(path.as_deref()),
        args::Command::Help => return print(args::HELP),
        args::Command::Version => return print(&format!("{NAME} {VERSION}\n")),
    };

    let config = Config::load(&options.config)?;
    let log_dir = match &config.logs.dir {
        Some(dir) => dir.clone(),
        None => paths::log_dir(Scope::System)?,
    };
    let mut log = LogConfig::new(log_dir, NAME);
    log.level = config.logs.level.into();
    log.keep_files = usize::from(config.logs.keep_days);
    log.stderr = options.stderr;
    let (tx, rx) = capture::channel();
    let _log_guard = capture::init(&log, Component::Server, tx)?;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("starting the runtime")?;
    runtime.block_on(async {
        let running = server::start(&config, state::system_clock()).await?;
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let collector = tokio::spawn(banc_server::diagnostics::collect(
            running.state.clone(),
            rx,
            stopped,
        ));
        tracing::info!(name: "started", version = VERSION, "server started");
        banc_platform::signal::shutdown()
            .await
            .context("waiting for the shutdown signal")?;
        tracing::info!(name: "stopping", "stopping");
        let result = running.shutdown().await;
        tracing::info!(name: "stopped", "server stopped");
        let _ = stop.send(());
        collector.await?;
        result
    })?;
    Ok(())
}

const RESET_EFFECTS: &str = "\
Every open session of this admin is closed, the browsers they used are
forgotten, and two-step sign-in is off.";

fn choose_password(config: &Config, admin: Option<&str>) -> anyhow::Result<()> {
    let name = banc_server::recovery::choose_password(
        &config.database_path(),
        admin,
        state::system_clock()(),
        banc_platform::terminal::read_hidden,
    )?;
    print(&format!(
        "The password of {name} is changed.\n\n\
         {RESET_EFFECTS}\n\
         After many failed attempts, signing in may have to wait up to 15 minutes.\n"
    ))
}

/// Opens nothing and changes nothing: the server may run meanwhile.
fn check_udp(config: Option<&Path>) -> anyhow::Result<()> {
    let setting = match config {
        Some(path) => Config::load(path)?.iroh.address_discovery,
        None => String::new(),
    };
    let mut hosts = direct::setting(&setting).context("iroh.address_discovery")?;
    let off = hosts.is_empty();
    if off {
        hosts = direct::setting("")?;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let checked = runtime.block_on(banc_link::check(&hosts))?;
    print(&banc_server::reach::text(&hosts, off, &checked))
}

/// See [`banc_server::backup::restore`]. The server that runs meanwhile is
/// not touched.
fn restore(config: &Config) -> anyhow::Result<()> {
    let input = std::io::BufReader::new(std::io::stdin().lock());
    let found = banc_server::backup::restore::stage(config, input, state::system_clock()())?;
    let hours = (state::system_clock()() - found.made_at).max(0) / 3600;
    let mut text = format!(
        "This backup is complete. It is {hours} hours old, with {} machines and these admins: {}.\n",
        found.machines,
        found.admins.join(", ")
    );
    if let Some(url) = &found.public_url {
        text += &format!("Its server answered at {url}.\n");
    }
    if !found.missing_packages.is_empty() {
        text += "Upload these packages again from the web admin, they are not in the backup:\n";
        for name in &found.missing_packages {
            text += &format!("  {name}\n");
        }
    }
    text += "Restart the server now: it starts with this backup.\n";
    print(&text)
}

fn print(text: &str) -> anyhow::Result<()> {
    std::io::stdout().write_all(text.as_bytes())?;
    Ok(())
}
