//! `zync`: command line (`docs/02-arquitetura.md`, "CLI"). Most commands talk to `zyncd`
//! over D-Bus; `login`, `pin`, `unpin`, `cache clear`, `config`, `accounts` and `open` of a
//! `.gdoc` also work without it, and `ls` always goes straight to the API (debugging).

mod accounts;
mod cache;
mod daemon;
mod failure;
mod login;
mod ls;
mod manage;
mod messages;
mod open;
mod pin;
mod session;
mod settings;

use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use tracing_subscriber::EnvFilter;
use zync_core::config::Config;
use zync_core::i18n::{Lang, LanguagePref};
use zync_core::paths::Paths;

use crate::failure::Failure;
use crate::messages::Messages;

#[derive(Parser)]
#[command(name = "zync", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Login {
        #[arg(long)]
        no_browser: bool,
    },
    Ls {
        email: String,
        path: Option<String>,
    },
    Pin {
        email: String,
        path: String,
    },
    Unpin {
        email: String,
        path: String,
    },
    Cache {
        #[command(subcommand)]
        action: CacheAction,
    },
    Logout {
        email: String,
    },
    Accounts,
    Status {
        #[arg(long)]
        json: bool,
    },
    Pause {
        email: String,
    },
    Resume {
        email: String,
    },
    Open {
        path: String,
    },
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
}

#[derive(Subcommand)]
enum CacheAction {
    Clear { email: String },
}

#[derive(Subcommand)]
enum ConfigAction {
    Get { key: Option<String> },
    Set { key: String, value: String },
}

/// What every subcommand needs.
pub struct Context {
    pub paths: Paths,
    pub config: Config,
    pub lang: Lang,
    pub msg: &'static Messages,
}

#[tokio::main]
async fn main() -> ExitCode {
    // Logs are for diagnosis (`RUST_LOG=zync=debug`); the user reads the messages below.
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("off")),
        )
        .with_writer(std::io::stderr)
        .init();

    // The language comes from config.toml (or the environment), so even --help is translated.
    let paths = Paths::from_env();
    let config = paths
        .as_ref()
        .ok()
        .map(|paths| Config::load(&paths.config_file()));
    let pref = match &config {
        Some(Ok(config)) => config.defaults.language,
        _ => LanguagePref::System,
    };
    let lang = Lang::resolve(pref);
    let msg = messages::get(lang);

    let matches = localized_command(msg).get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => err.exit(),
    };
    let ctx = match (paths, config) {
        (Ok(paths), Some(Ok(config))) => Context {
            paths,
            config,
            lang,
            msg,
        },
        (Err(err), _) => return Failure::Other(err.into()).report(msg),
        (_, Some(Err(err))) => return Failure::invalid_config(msg, &err).report(msg),
        (Ok(_), None) => return ExitCode::FAILURE,
    };

    let result = match cli.command {
        Command::Login { no_browser } => login::run(&ctx, no_browser).await,
        Command::Ls { email, path } => ls::run(&ctx, &email, path.as_deref()).await,
        Command::Pin { email, path } => pin::run(&ctx, &email, &path, true).await,
        Command::Unpin { email, path } => pin::run(&ctx, &email, &path, false).await,
        Command::Cache {
            action: CacheAction::Clear { email },
        } => cache::clear(&ctx, &email).await,
        Command::Logout { email } => manage::logout(&ctx, &email).await,
        Command::Accounts => accounts::accounts(&ctx).await,
        Command::Status { json } => accounts::status(&ctx, json).await,
        Command::Pause { email } => manage::set_paused(&ctx, &email, true).await,
        Command::Resume { email } => manage::set_paused(&ctx, &email, false).await,
        Command::Open { path } => open::run(&ctx, &path).await,
        Command::Config {
            action: ConfigAction::Get { key },
        } => settings::get(&ctx, key.as_deref()).await,
        Command::Config {
            action: ConfigAction::Set { key, value },
        } => settings::set(&ctx, &key, &value).await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.report(msg),
    }
}

fn localized_command(msg: &'static Messages) -> clap::Command {
    Cli::command()
        .about(msg.about)
        .mut_subcommand("login", |cmd| {
            cmd.about(msg.login_about)
                .mut_arg("no_browser", |arg| arg.help(msg.login_no_browser))
        })
        .mut_subcommand("ls", |cmd| {
            cmd.about(msg.ls_about)
                .mut_arg("email", |arg| arg.help(msg.ls_email))
                .mut_arg("path", |arg| arg.help(msg.ls_path))
        })
        .mut_subcommand("pin", |cmd| {
            cmd.about(msg.pin_about)
                .mut_arg("email", |arg| arg.help(msg.ls_email))
                .mut_arg("path", |arg| arg.help(msg.mount_path))
        })
        .mut_subcommand("unpin", |cmd| {
            cmd.about(msg.unpin_about)
                .mut_arg("email", |arg| arg.help(msg.ls_email))
                .mut_arg("path", |arg| arg.help(msg.mount_path))
        })
        .mut_subcommand("cache", |cmd| {
            cmd.about(msg.cache_about).mut_subcommand("clear", |cmd| {
                cmd.about(msg.cache_clear_about)
                    .mut_arg("email", |arg| arg.help(msg.ls_email))
            })
        })
        .mut_subcommand("logout", |cmd| {
            cmd.about(msg.logout_about)
                .mut_arg("email", |arg| arg.help(msg.ls_email))
        })
        .mut_subcommand("accounts", |cmd| cmd.about(msg.accounts_about))
        .mut_subcommand("status", |cmd| {
            cmd.about(msg.status_about)
                .mut_arg("json", |arg| arg.help(msg.status_json))
        })
        .mut_subcommand("pause", |cmd| {
            cmd.about(msg.pause_about)
                .mut_arg("email", |arg| arg.help(msg.ls_email))
        })
        .mut_subcommand("resume", |cmd| {
            cmd.about(msg.resume_about)
                .mut_arg("email", |arg| arg.help(msg.ls_email))
        })
        .mut_subcommand("open", |cmd| {
            cmd.about(msg.open_about)
                .mut_arg("path", |arg| arg.help(msg.open_path))
        })
        .mut_subcommand("config", |cmd| {
            cmd.about(msg.config_about)
                .mut_subcommand("get", |cmd| {
                    cmd.about(msg.config_get_about)
                        .mut_arg("key", |arg| arg.help(msg.config_key))
                })
                .mut_subcommand("set", |cmd| {
                    cmd.about(msg.config_set_about)
                        .mut_arg("key", |arg| arg.help(msg.config_key))
                        .mut_arg("value", |arg| arg.help(msg.config_value))
                })
        })
}
