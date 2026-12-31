//! Download throughput from Drive with different request strategies (M7 measurement).
//! Read-only: lists the account's largest files and reads ranges of one of them.
//!
//! ```text
//! cargo run --release -p zync-core --example download_bench -- <email> [MiB per strategy]
//! cargo run --release -p zync-core --example download_bench -- <email> <MiB> cache
//! cargo run --release -p zync-core --example download_bench -- <email> <MiB> list
//! ```
//!
//! `list` times five 1 000-item pages of `files.list` with the fields the mount asks for.
//! `cache` reads through `ContentStore` (a temporary cache) in sequential 128 KiB reads, as
//! the kernel does through the mount, instead of the raw request strategies.

#![allow(clippy::too_many_arguments)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use zync_core::Email;
use zync_core::auth::{
    AuthProvider, OAuthClient, OAuthEndpoints, OAuthProvider, SystemTokenStore, TokenStore,
};
use zync_core::config::Config;
use zync_core::paths::Paths;

const API: &str = "https://www.googleapis.com/drive/v3/files";
const MIB: u64 = 1024 * 1024;

async fn get_range(
    client: &reqwest::Client,
    token: &str,
    id: &str,
    start: u64,
    end: u64,
) -> anyhow::Result<(u64, Duration)> {
    let begin = Instant::now();
    let response = client
        .get(format!("{API}/{id}"))
        .query(&[("alt", "media"), ("supportsAllDrives", "true")])
        .bearer_auth(token)
        .header("Range", format!("bytes={start}-{}", end - 1))
        .send()
        .await?
        .error_for_status()?;
    let first_byte = begin.elapsed();
    let mut response = response;
    let mut got = 0;
    while let Some(bytes) = response.chunk().await? {
        got += bytes.len() as u64;
    }
    Ok((got, first_byte))
}

/// `parallel` requests of `total / parallel` bytes each, from `offset`.
async fn strategy(
    name: &str,
    client: &reqwest::Client,
    token: &str,
    id: &str,
    offset: u64,
    total: u64,
    parallel: u64,
    piece: Option<u64>,
) -> anyhow::Result<()> {
    let begin = Instant::now();
    let mut ttfb = Vec::new();
    let mut got = 0;
    if let Some(piece) = piece {
        // Sequential pieces, one after the other (the mount's current pattern).
        let mut at = offset;
        while at < offset + total {
            let (n, first) = get_range(client, token, id, at, at + piece).await?;
            got += n;
            ttfb.push(first);
            at += piece;
        }
    } else {
        let part = total / parallel;
        let tasks = (0..parallel).map(|i| {
            let start = offset + i * part;
            get_range(client, token, id, start, start + part)
        });
        for result in futures_util::future::join_all(tasks).await {
            let (n, first) = result?;
            got += n;
            ttfb.push(first);
        }
    }
    let secs = begin.elapsed().as_secs_f64();
    let avg_ttfb = ttfb.iter().map(Duration::as_secs_f64).sum::<f64>() / ttfb.len() as f64;
    println!(
        "{name:<34} {:>6.1} MB/s  {:>5.1} s  first byte {:>4.0} ms",
        got as f64 / secs / 1e6,
        secs,
        avg_ttfb * 1000.0
    );
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let email = Email::parse(&args.next().ok_or_else(|| anyhow::anyhow!("e-mail?"))?)?;
    let mib: u64 = args.next().map_or(Ok(32), |n| n.parse())?;
    let paths = Paths::from_env()?;
    let config = Config::load(&paths.config_file())?;
    let oauth = OAuthClient::new(config.oauth_credentials()?, OAuthEndpoints::google())?;
    let store: Arc<dyn TokenStore> = Arc::new(SystemTokenStore::system(&paths));
    let tokens = {
        let (store, email) = (Arc::clone(&store), email.clone());
        tokio::task::spawn_blocking(move || store.load(&email)).await??
    }
    .ok_or_else(|| anyhow::anyhow!("not signed in"))?;
    let provider = Arc::new(OAuthProvider::new(email, tokens, oauth, store));
    let token = provider.access_token().await?;
    let token = token.expose();

    let h2 = reqwest::Client::builder().build()?;
    let h1 = reqwest::Client::builder().http1_only().build()?;
    let list: serde_json::Value = h2
        .get(API)
        .query(&[
            ("orderBy", "quotaBytesUsed desc"),
            ("pageSize", "20"),
            ("q", "trashed = false"),
            ("fields", "files(id,size,mimeType)"),
            ("spaces", "drive"),
        ])
        .bearer_auth(token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let total = mib * MIB;
    let file = list["files"]
        .as_array()
        .and_then(|files| {
            files.iter().find(|f| {
                f["size"]
                    .as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0)
                    >= total * 6
            })
        })
        .ok_or_else(|| anyhow::anyhow!("no file of {} MiB or more", mib * 6))?;
    let id = file["id"].as_str().unwrap_or_default().to_owned();
    let size: u64 = file["size"].as_str().unwrap_or("0").parse()?;
    println!(
        "file of {:.0} MB ({}), {mib} MiB per strategy, distinct offsets",
        size as f64 / 1e6,
        file["mimeType"].as_str().unwrap_or("?")
    );

    match args.next().as_deref() {
        Some("cache") => return through_cache(provider, id, size, total).await,
        Some("list") => return list_pages(&h2, token).await,
        _ => {}
    }
    let mut offset = 0;
    let mut next = || {
        let at = offset;
        offset += total;
        at
    };
    strategy(
        "h2, 4 MiB pieces in sequence",
        &h2,
        token,
        &id,
        next(),
        total,
        1,
        Some(4 * MIB),
    )
    .await?;
    strategy("h2, one request", &h2, token, &id, next(), total, 1, None).await?;
    strategy("h1, one request", &h1, token, &id, next(), total, 1, None).await?;
    strategy(
        "h2, 4 parallel requests",
        &h2,
        token,
        &id,
        next(),
        total,
        4,
        None,
    )
    .await?;
    strategy(
        "h1, 4 parallel requests",
        &h1,
        token,
        &id,
        next(),
        total,
        4,
        None,
    )
    .await?;
    strategy(
        "h1, 8 parallel requests",
        &h1,
        token,
        &id,
        next(),
        total,
        8,
        None,
    )
    .await?;
    Ok(())
}

async fn through_cache(
    provider: Arc<OAuthProvider>,
    id: String,
    size: u64,
    total: u64,
) -> anyhow::Result<()> {
    use zync_core::cache::{CacheBudget, ContentStore, FileRef};
    use zync_core::drive::DriveClient;
    use zync_core::store::Store;

    let dir = tempfile::tempdir()?;
    let store = Arc::new(Store::open(&dir.path().join("meta.db"))?);
    let drive = DriveClient::new(provider)?;
    let cache = ContentStore::new(
        &dir.path().join("content"),
        drive,
        store,
        CacheBudget::unlimited(),
    )?;
    let file = FileRef {
        drive_id: id,
        size,
        tag: "bench".into(),
    };
    cache.open(&file)?;
    let begin = Instant::now();
    let mut offset = 0;
    let mut slowest = Duration::ZERO;
    while offset < total {
        let read = Instant::now();
        let bytes = cache.read(&file, offset, 128 * 1024).await?;
        slowest = slowest.max(read.elapsed());
        offset += bytes.len() as u64;
    }
    let secs = begin.elapsed().as_secs_f64();
    println!(
        "cache, sequential 128 KiB reads    {:>6.1} MB/s  {:>5.1} s  slowest read {:>4.0} ms",
        total as f64 / secs / 1e6,
        secs,
        slowest.as_secs_f64() * 1000.0
    );
    cache.release(&file.drive_id);
    Ok(())
}

async fn list_pages(client: &reqwest::Client, token: &str) -> anyhow::Result<()> {
    let wanted =
        std::env::var("FIELDS").unwrap_or_else(|_| zync_core::drive::FILE_FIELDS.to_owned());
    let fields = format!("nextPageToken,files({wanted})");
    let mut page_token: Option<String> = None;
    let begin = Instant::now();
    let mut items = 0;
    for page in 1..=5 {
        let start = Instant::now();
        let mut query = vec![
            ("q", "trashed = false".to_owned()),
            ("pageSize", "1000".to_owned()),
            ("fields", fields.clone()),
            ("supportsAllDrives", "true".to_owned()),
        ];
        if let Some(t) = &page_token {
            query.push(("pageToken", t.clone()));
        }
        let body: serde_json::Value = client
            .get(API)
            .query(&query)
            .bearer_auth(token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let n = body["files"].as_array().map_or(0, Vec::len);
        items += n;
        println!(
            "page {page}: {n} items in {:.2} s",
            start.elapsed().as_secs_f64()
        );
        page_token = body["nextPageToken"].as_str().map(str::to_owned);
        if page_token.is_none() {
            break;
        }
    }
    println!("{items} items in {:.2} s", begin.elapsed().as_secs_f64());
    Ok(())
}
