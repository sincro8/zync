//! `zync config get [key]` and `zync config set <key> <value>`: the `[defaults]` of
//! `config.toml`, through the daemon when it runs (it applies them at once) or straight in
//! the file otherwise.

use serde_json::{Map, Value};
use zync_core::dbus::Daemon1Proxy;

use crate::Context;
use crate::daemon;
use crate::failure::Failure;
use crate::messages::fill;

fn as_object(json: &str) -> Result<Map<String, Value>, Failure> {
    match serde_json::from_str(json)? {
        Value::Object(object) => Ok(object),
        _ => Err(Failure::Other(anyhow::anyhow!(
            "the settings are not an object"
        ))),
    }
}

/// Strings without quotes; everything else as JSON.
fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn unknown(ctx: &Context, key: &str, settings: &Map<String, Value>) -> Failure {
    let keys = settings.keys().cloned().collect::<Vec<_>>().join(", ");
    Failure::User(fill(
        ctx.msg.err_unknown_setting,
        &[("key", key), ("keys", &keys)],
    ))
}

async fn current(
    ctx: &Context,
    daemon: Option<&Daemon1Proxy<'_>>,
) -> Result<Map<String, Value>, Failure> {
    let json = match daemon {
        Some(proxy) => proxy
            .get_config()
            .await
            .map_err(|err| Failure::daemon(ctx, err))?,
        None => serde_json::to_string(&ctx.config.defaults)?,
    };
    as_object(&json)
}

pub async fn get(ctx: &Context, key: Option<&str>) -> Result<(), Failure> {
    let daemon = daemon::find().await;
    let settings = current(ctx, daemon.as_ref()).await?;
    match key {
        Some(key) => {
            let value = settings
                .get(key)
                .ok_or_else(|| unknown(ctx, key, &settings))?;
            println!("{}", shown(value));
        }
        None => {
            for (key, value) in &settings {
                println!("{key} = {}", shown(value));
            }
        }
    }
    Ok(())
}

pub async fn set(ctx: &Context, key: &str, raw: &str) -> Result<(), Failure> {
    let daemon = daemon::find().await;
    let settings = current(ctx, daemon.as_ref()).await?;
    if !settings.contains_key(key) {
        return Err(unknown(ctx, key, &settings));
    }
    // Numbers and booleans as such; anything else is text.
    let value = match serde_json::from_str::<Value>(raw) {
        Ok(value @ (Value::Number(_) | Value::Bool(_))) => value,
        _ => Value::String(raw.to_owned()),
    };
    let mut patch = Map::new();
    patch.insert(key.to_owned(), value.clone());
    let patch = Value::Object(patch).to_string();
    match daemon {
        Some(proxy) => proxy
            .set_config(&patch)
            .await
            .map_err(|err| Failure::daemon(ctx, err))?,
        None => {
            let defaults = ctx
                .config
                .defaults
                .merged(&patch)
                .map_err(|err| Failure::invalid_config(ctx.msg, &err))?;
            let mut config = ctx.config.clone();
            config.defaults = defaults;
            config
                .save(&ctx.paths.config_file())
                .map_err(|err| Failure::config(ctx, err))?;
        }
    }
    println!(
        "{}",
        fill(
            ctx.msg.setting_saved,
            &[("key", key), ("value", &shown(&value))]
        )
    );
    Ok(())
}
