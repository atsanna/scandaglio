// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Scandaglio: a general-purpose, multilingual search engine.
//!
//!   scandaglio crawl      crawl the web starting from seeds.txt
//!   scandaglio index      build the index (PageRank, anchor text, duplicates)
//!   scandaglio serve      start the search server
//!   scandaglio search     search from the command line
//!   scandaglio evaluate   measure ranking on the test set

mod admin;
mod netguard;
mod backup;
mod ai;
mod answers;
mod bangs;
mod cleanup;
mod config;
mod crawl;
mod eval;
mod i18n;
mod gpu;
mod import;
mod kiwix;
mod lock;
mod maps;
mod mcp;
mod pagetext;
mod index;
mod lists;
mod parse;
mod profiles;
mod quality;
mod search;
mod semantic;
mod settings;
mod store;
mod text;
mod trackers;
mod urlnorm;
mod vision;
mod web;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Parser)]
#[command(name = "scandaglio", version, about = "General-purpose search engine in Rust")]
struct Cli {
    /// Configuration file
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Data folder (crawler archive and index)
    #[arg(long, global = true)]
    data: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

// Commands and options are in English; the Italian names of earlier versions
// stay as hidden aliases, so existing scripts and schedules keep working.
#[derive(Subcommand)]
enum Cmd {
    /// Crawl the web starting from the seeds (defaults in scandaglio.toml)
    Crawl {
        /// File with one start URL per line
        #[arg(long)]
        seeds: Option<PathBuf>,
        /// Maximum number of pages to archive
        #[arg(long)]
        max_pages: Option<usize>,
        /// Maximum number of pages per site
        #[arg(long)]
        max_per_host: Option<usize>,
        /// Sites downloaded in parallel
        #[arg(long)]
        concurrency: Option<usize>,
        /// Minimum pause between two requests to the same site (milliseconds)
        #[arg(long)]
        delay_ms: Option<u64>,
        /// Maximum link distance from the seeds
        #[arg(long)]
        max_depth: Option<u32>,
        /// Maximum share of one language among archived pages (0-1, 1 = no limit)
        #[arg(long)]
        max_lang_share: Option<f64>,
        /// Languages to visit first, comma-separated (it,fr)
        #[arg(long, value_delimiter = ',')]
        favor_langs: Option<Vec<String>>,
        /// Sites or pages to suggest, in addition to those in the file (repeatable)
        #[arg(long)]
        suggest: Vec<String>,
    },
    /// Recheck old pages, read feeds, remove pages and sites that are gone
    #[command(alias = "aggiorna")]
    Refresh,
    /// Create scandaglio.toml and seeds.txt next to the executable (or in the given folder), if missing
    Init {
        /// Folder to create them in (for example a container's data folder)
        #[arg(long, alias = "cartella")]
        dir: Option<PathBuf>,
    },
    /// Download or update the lists: adult sites for SafeSearch (UT1) and third-party trackers (EasyPrivacy)
    #[command(alias = "liste")]
    Lists {
        /// Only one list: safesearch or tracker (default: all)
        which: Option<String>,
    },
    /// Compress the text of archived pages and reclaim space
    #[command(alias = "compatta")]
    Compact,
    /// Import pages from Common Crawl: path or URL of a WET file, "latest" or "all"
    #[command(alias = "importa")]
    Import {
        source: String,
        /// Maximum pages in the archive (default: crawl.max_pages)
        #[arg(long)]
        max_pages: Option<usize>,
    },
    /// Back up archive, settings, configuration and state files into backup.dir (with --full also the index)
    Backup {
        /// Also index, vectors, quality and similar sites (default: backup.full)
        #[arg(long, alias = "completo")]
        full: bool,
    },
    /// Verify a backup and, with --yes, restore it (the current files are set aside)
    #[command(alias = "ripristina")]
    Restore {
        file: PathBuf,
        /// Really restore (without it: verify only)
        #[arg(long, alias = "si")]
        yes: bool,
    },
    /// Import the chosen Kiwix packages (Wikipedia and other Wikimedia projects) and remove those no longer chosen
    Kiwix,
    /// Set (or change) the administration password; only its hash is stored
    Password {
        /// Remove the password (administration open again, local addresses only)
        #[arg(long, alias = "rimuovi")]
        remove: bool,
    },
    /// Download or update map data: tiles, places, files (no argument: everything)
    #[command(alias = "mappe")]
    Maps {
        /// Only one part: tiles, satellite, terrain, addresses, places or files
        part: Option<String>,
        /// Download again packages already present
        #[arg(long, alias = "rifai")]
        redownload: bool,
    },
    /// MCP server on stdin/stdout, for Claude and other assistants (search and configuration)
    Mcp,
    /// Copy the language catalogs into lang/, next to the configuration, to translate or fix them
    #[command(alias = "lingue")]
    Langs,
    /// Compute semantic vectors of new or changed pages (low priority)
    #[command(alias = "vettori")]
    Vectors,
    /// Compute vectors of new images to search them by content (images.enabled; low priority)
    #[command(alias = "immagini")]
    Images,
    /// Compute text quality scores from the semantic vectors (a few seconds)
    #[command(alias = "qualita")]
    Quality {
        /// Instead of computing: train a head on this JSONL file (lines with "text", "score" from 0 to 5, "lang")
        #[arg(long, alias = "addestra")]
        train: Option<PathBuf>,
        /// With --train: also measure the head on this test set (same format)
        #[arg(long, alias = "prova")]
        test: Option<PathBuf>,
        /// With --train: where to write the head (default: data/models/qualita.json)
        #[arg(long, alias = "uscita")]
        output: Option<PathBuf>,
    },
    /// Download the models: semantic (multilingual-e5-small, about 470 MB), the reranker if enabled, language (fastText lid.176, about 1 MB), images if enabled (SigLIP 2, about 1.5 GB)
    #[command(alias = "modello")]
    Model {
        /// Only one: semantic, reranker, language or images (without: semantic, the reranker if rerank.enabled, language if crawl.lang_model is not "whatlang", images if images.enabled)
        which: Option<String>,
    },
    /// Build the index from the crawler archive
    Index {
        /// Only new or re-downloaded pages, without rebuilding everything
        #[arg(long, alias = "nuove")]
        new: bool,
    },
    /// Start the search server
    Serve {
        #[arg(long)]
        addr: Option<String>,
    },
    /// Start the administration service (local addresses only)
    Admin {
        #[arg(long)]
        addr: Option<String>,
    },
    /// Search from the command line
    Search {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        query: Vec<String>,
        #[arg(long, default_value_t = 1)]
        page: usize,
        /// Ranking profile (key, from data/profili.toml), before the query
        #[arg(long, alias = "profilo")]
        profile: Option<String>,
    },
    /// Measure ranking on the test set (data/valutazione.toml) and save the run
    #[command(alias = "valuta")]
    Evaluate {
        /// Configuration to compare, repeatable: "name: section.key=value …" (without: eval.variants)
        #[arg(long = "variant", alias = "variante")]
        variants: Vec<String>,
        /// Only the queries that contain this text
        #[arg(long, alias = "solo")]
        only: Option<String>,
        /// Do not save the run in data/valutazione/
        #[arg(long, alias = "senza-salvare")]
        no_save: bool,
        /// Only check that the expected results are in the index
        #[arg(long, alias = "verifica")]
        check: bool,
        /// Ranking profile to apply to all configurations (key, from data/profili.toml)
        #[arg(long, alias = "profilo")]
        profile: Option<String>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,html5ever=error,selectors=error,tantivy=warn,rustls=off,rustls_platform_verifier=off".into()),
        )
        .with_target(false)
        // Logs go to stderr: stdout carries the MCP server messages.
        .with_writer(std::io::stderr)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .init();
    let cli = Cli::parse();
    if let Cmd::Init { dir } = &cli.cmd {
        return init(dir.clone());
    }
    // Configuration: the one given, otherwise next to the executable, then here.
    let config_path = cli.config.clone().or_else(config::find);
    let mut cfg = match &config_path {
        Some(p) => config::Config::load(p, cli.config.is_some())?,
        None => config::Config::default(),
    };
    let base = config_path
        .as_ref()
        .and_then(|p| p.canonicalize().ok())
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .or_else(config::exe_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    cfg.resolve_paths(&base);
    i18n::set_override_dir(Some(base.join("lang")));
    config::set_base_dir(base.clone());
    if let Some(d) = cli.data.clone() {
        cfg.data = d;
    }
    let data = cfg.data.clone();
    if !matches!(cli.cmd, Cmd::Search { .. } | Cmd::Evaluate { .. }) {
        match &config_path {
            Some(p) => tracing::info!("configuration: {}", p.display()),
            None => tracing::info!("no {}: using defaults", config::FILE_NAME),
        }
        tracing::info!("data: {}", data.display());
    }
    config::set_current(cfg.clone());
    // Jobs that write to the archive or the index run one at a time.
    let _writer = match &cli.cmd {
        Cmd::Crawl { .. } | Cmd::Refresh | Cmd::Import { .. } | Cmd::Kiwix | Cmd::Compact | Cmd::Index { .. } | Cmd::Restore { yes: true, .. } => {
            Some(lock::Lock::take(&data, lock::WRITER, "job refused")?)
        }
        _ => None,
    };
    // With crawl.lang_model = "fasttext" the jobs that read pages need the language model.
    if matches!(cli.cmd, Cmd::Crawl { .. } | Cmd::Refresh | Cmd::Kiwix) {
        text::langid::ensure_model(&data).await;
    }
    match cli.cmd {
        Cmd::Init { .. } => unreachable!(),
        Cmd::Crawl { seeds, max_pages, max_per_host, concurrency, delay_ms, max_depth, max_lang_share, favor_langs, suggest } => {
            let c = &mut cfg.crawl;
            if let Some(v) = seeds { c.seeds = v; }
            if let Some(v) = max_pages { c.max_pages = v; }
            if let Some(v) = max_per_host { c.max_per_host = v; }
            if let Some(v) = concurrency { c.concurrency = v; }
            if let Some(v) = delay_ms { c.delay_ms = v; }
            if let Some(v) = max_depth { c.max_depth = v; }
            if let Some(v) = max_lang_share { c.max_lang_share = v; }
            if let Some(v) = favor_langs { c.favor_langs = v; }
            c.suggest.extend(suggest);
            cfg.validate()?;
            config::set_current(cfg.clone());
            crawl::run(crawl_config(&cfg, data, false)?).await
        }
        Cmd::Refresh => crawl::run(crawl_config(&cfg, data, true)?).await,
        Cmd::Import { source, max_pages } => {
            // import::run takes the Italian keywords of earlier versions.
            let source = match source.as_str() {
                "latest" => "ultimo".to_string(),
                "all" => "tutti".to_string(),
                _ => source,
            };
            import::run(&data, &source, max_pages.unwrap_or(cfg.crawl.max_pages)).await
        }
        Cmd::Kiwix => kiwix::run(&data).await,
        Cmd::Backup { full } => {
            let _lock = lock::Lock::take(&data, "backup.lock", "backup")?;
            let (data, base, cfg_file) = (data.clone(), base.clone(), config_path.clone());
            let full = full || cfg.backup.full;
            tokio::task::spawn_blocking(move || backup::create(&data, &base, cfg_file.as_deref(), &backup::dir(&base), full).map(|_| ())).await?
        }
        Cmd::Restore { file, yes } => {
            let (data, base) = (data.clone(), base.clone());
            tokio::task::spawn_blocking(move || backup::restore(&data, &base, &file, yes)).await?
        }
        Cmd::Compact => {
            let (n, trimmed) = store::compact(&data.join("crawl.db"), cfg.crawl.queue_per_host, cfg.crawl.max_frontier)?;
            tracing::info!("compressed {n} pages, removed {trimmed} surplus queued URLs");
            Ok(())
        }
        Cmd::Model { which } => {
            let (sem, rer, lid, img) = match which.as_deref() {
                None => (true, cfg.rerank.enabled, cfg.crawl.lang_model != "whatlang", cfg.images.enabled),
                Some("semantic" | "semantico") => (true, false, false, false),
                Some("reranker") => (false, true, false, false),
                Some("language" | "lingua") => (false, false, true, false),
                Some("images" | "immagini") => (false, false, false, true),
                Some(x) => anyhow::bail!("unknown model \"{x}\": semantic, reranker, language or images"),
            };
            if lid {
                text::langid::download(&data).await?;
            }
            if sem {
                semantic::download::download(&data).await?;
            }
            if rer {
                semantic::download::download_rerank(&data, &cfg.rerank.model).await?;
            }
            if img {
                vision::download::download(&data, &cfg.images.model).await?;
            }
            Ok(())
        }
        Cmd::Lists { which } => lists::update(&data, which.as_deref()).await,
        Cmd::Index { new } => {
            let semantic = cfg.semantic.enabled && semantic::download::is_present(&data);
            // Without an index already built (fresh install) do a full rebuild.
            if new && data.join("index").join(index::BUILD_INFO).exists() {
                tokio::task::spawn_blocking(move || index::add_new(&data)).await??;
            } else {
                tokio::task::spawn_blocking(move || index::build(&data)).await??;
            }
            if semantic {
                tracing::info!("for semantic search: scandaglio vectors (computes only new or changed pages)");
            }
            Ok(())
        }
        Cmd::Password { remove } => admin::auth::set_from_terminal(&data, remove),
        Cmd::Maps { part, redownload } => {
            let _lock = lock::Lock::take(&data, "mappe.lock", "map download")?;
            // maps::download takes the Italian part names of earlier versions.
            let part = part.map(|p| match p.as_str() {
                "tiles" => "tile".to_string(),
                "terrain" => "terreno".to_string(),
                "addresses" => "indirizzi".to_string(),
                "places" => "luoghi".to_string(),
                "files" => "file".to_string(),
                _ => p,
            });
            maps::download(&data, part.as_deref(), redownload).await
        }
        Cmd::Mcp => {
            let path = config_path.clone();
            tokio::task::spawn_blocking(move || mcp::serve(&data, path)).await?
        }
        Cmd::Langs => {
            for p in i18n::export(&base.join("lang"))? {
                println!("created: {}", p.display());
            }
            println!("available languages: {}", i18n::available().iter().map(|(c, n)| format!("{c} ({n})")).collect::<Vec<_>>().join(", "));
            Ok(())
        }
        Cmd::Vectors => {
            anyhow::ensure!(cfg.semantic.enabled, "semantic search is off (semantic.enabled = false)");
            let n = tokio::task::spawn_blocking(move || semantic::compute(&data)).await??;
            tracing::info!("vectors computed: {n}");
            Ok(())
        }
        Cmd::Images => {
            anyhow::ensure!(cfg.images.enabled, "image search by content is off (images.enabled = false)");
            let s = vision::job::run(&data).await?;
            tracing::info!("image vectors: {}", s.describe());
            Ok(())
        }
        Cmd::Quality { train: Some(input), test, output } => {
            let out = output.unwrap_or_else(|| data.join("models").join("qualita.json"));
            if let Some(dir) = out.parent() {
                std::fs::create_dir_all(dir)?;
            }
            tokio::task::spawn_blocking(move || quality::train::train(&data, &input, test.as_deref(), &out)).await?
        }
        Cmd::Quality { .. } => {
            let s = tokio::task::spawn_blocking(move || quality::run(&data)).await??;
            tracing::info!("text quality: {}", s.describe());
            Ok(())
        }
        Cmd::Serve { addr } => {
            let addr = addr.unwrap_or(cfg.server.addr);
            let path = config_path.clone();
            let state = tokio::task::spawn_blocking(move || web::AppState::open(&data, path)).await??;
            web::serve(state, &addr).await
        }
        Cmd::Admin { addr } => {
            let addr = addr.unwrap_or(cfg.admin.addr.clone());
            let ctx = admin::Context { data, config: config_path.clone(), server_addr: cfg.server.addr.clone() };
            admin::serve(ctx, &addr, cfg.admin.allow_remote).await
        }
        Cmd::Evaluate { variants, only, no_save, check, profile } => {
            // Variants change only some values of the configuration file in use.
            let text = config_path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
            let opts = eval::Options { only, save: !no_save, check_only: check, profile };
            tokio::task::spawn_blocking(move || eval::command(&data, &text, &variants, &opts)).await?
        }
        Cmd::Search { query, page, profile } => {
            let mut engine = search::Engine::open(&data.join("index"))?;
            // Like the public server: semantic search if enabled, site weights, reranker per [rerank].
            engine.set_semantic(cfg.semantic.enabled.then(|| search::Semantic::load(&data)).flatten());
            engine.set_visual(search::Visual::load(&data));
            engine.set_boosts(search::Boosts::load(&data).unwrap_or_default());
            engine.warm_up();
            let profile = match profile.as_deref() {
                Some(k) => Some(std::sync::Arc::new(profiles::Active::new(std::sync::Arc::new(profiles::store::find(&data, k)?), &cfg)?)),
                None => None,
            };
            let opts = search::SearchOptions { page, profile, ..Default::default() };
            let r = engine.search(&query.join(" "), &opts)?;
            println!("{} results in {:.1} ms", r.total, r.took_ms);
            if let Some(s) = &r.suggestion {
                println!("Did you mean: {s}");
            }
            for (i, h) in r.hits.iter().enumerate() {
                let q = h.quality.map(|q| format!(" quality={q:.1}")).unwrap_or_default();
                println!("{:>2}. {}\n    {}  [{}] pr={:.2} score={:.2}{q}", i + 1 + (page - 1) * r.per_page, h.title, h.url, h.lang, h.pagerank, h.score);
            }
            if !r.related.is_empty() {
                println!("Related searches: {}", r.related.join(" · "));
            }
            Ok(())
        }
    }
}

/// Create configuration and seeds next to the executable, leaving existing ones untouched.
fn init(dir: Option<PathBuf>) -> Result<()> {
    let dir = match dir {
        Some(d) => {
            std::fs::create_dir_all(&d)?;
            d
        }
        None => config::exe_dir().context("executable folder not found")?,
    };
    for (name, text) in [(config::FILE_NAME, config::TEMPLATE), ("seeds.txt", config::SEEDS_TEMPLATE)] {
        let path = dir.join(name);
        if path.exists() {
            println!("already exists, left as is: {}", path.display());
        } else {
            std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
            println!("created: {}", path.display());
        }
    }
    println!("data will go in: {}", dir.join("data").display());
    Ok(())
}

/// Crawler options from the configuration; `refresh` for the refresh job.
fn crawl_config(cfg: &config::Config, data: PathBuf, refresh: bool) -> Result<crawl::CrawlConfig> {
    let c = &cfg.crawl;
    let seeds = if refresh {
        vec![]
    } else {
        std::fs::read_to_string(&c.seeds)
            .with_context(|| format!("reading {}", c.seeds.display()))?
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(String::from)
            .collect()
    };
    Ok(crawl::CrawlConfig {
        data,
        seeds,
        max_pages: c.max_pages,
        max_per_host: c.max_per_host,
        concurrency: c.concurrency,
        delay: Duration::from_millis(c.delay_ms),
        max_depth: c.max_depth,
        max_lang_share: c.max_lang_share,
        favor_langs: c.favor_langs.iter().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect(),
        suggest: if refresh { vec![] } else { c.suggest.clone() },
        refresh: refresh.then(|| cfg.refresh.clone()),
    })
}
