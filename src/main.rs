//! Scandaglio: motore di ricerca generalista e multilingue.
//!
//!   scandaglio crawl    scandaglia il web a partire da seeds.txt
//!   scandaglio index    costruisce l'indice (PageRank, testo dei link, duplicati)
//!   scandaglio serve    avvia il server di ricerca
//!   scandaglio search   cerca dalla riga di comando

mod crawl;
mod index;
mod parse;
mod search;
mod store;
mod text;
mod urlnorm;
mod web;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[derive(Parser)]
#[command(name = "scandaglio", about = "Motore di ricerca generalista in Rust")]
struct Cli {
    /// Cartella dei dati (archivio del crawler e indice)
    #[arg(long, default_value = "data", global = true)]
    data: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Scandaglia il web partendo dai semi
    Crawl {
        /// File con un URL di partenza per riga
        #[arg(long, default_value = "seeds.txt")]
        seeds: PathBuf,
        /// Numero massimo di pagine da archiviare
        #[arg(long, default_value_t = 10_000)]
        max_pages: usize,
        /// Numero massimo di pagine per sito
        #[arg(long, default_value_t = 200)]
        max_per_host: usize,
        /// Siti scaricati in parallelo
        #[arg(long, default_value_t = 48)]
        concurrency: usize,
        /// Pausa minima fra due richieste allo stesso sito (millisecondi)
        #[arg(long, default_value_t = 1000)]
        delay_ms: u64,
        /// Distanza massima in link dai semi
        #[arg(long, default_value_t = 6)]
        max_depth: u32,
    },
    /// Costruisce l'indice dall'archivio del crawler
    Index,
    /// Avvia il server di ricerca
    Serve {
        #[arg(long, default_value = "127.0.0.1:8077")]
        addr: String,
    },
    /// Cerca dalla riga di comando
    Search {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        query: Vec<String>,
        #[arg(long, default_value_t = 1)]
        page: usize,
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
        .init();
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Crawl { seeds, max_pages, max_per_host, concurrency, delay_ms, max_depth } => {
            let seeds = std::fs::read_to_string(&seeds)
                .with_context(|| format!("lettura di {}", seeds.display()))?
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(String::from)
                .collect();
            crawl::run(crawl::CrawlConfig {
                data: cli.data,
                seeds,
                max_pages,
                max_per_host,
                concurrency,
                delay: Duration::from_millis(delay_ms),
                max_depth,
            })
            .await
        }
        Cmd::Index => tokio::task::spawn_blocking(move || index::build(&cli.data)).await?,
        Cmd::Serve { addr } => {
            let dir = cli.data.join("index");
            let engine = tokio::task::spawn_blocking(move || search::Engine::open(&dir)).await??;
            web::serve(Arc::new(engine), &addr).await
        }
        Cmd::Search { query, page } => {
            let engine = search::Engine::open(&cli.data.join("index"))?;
            let r = engine.search(&query.join(" "), page)?;
            println!("{} risultati in {:.1} ms", r.total, r.took_ms);
            if let Some(s) = &r.suggestion {
                println!("Forse cercavi: {s}");
            }
            for (i, h) in r.hits.iter().enumerate() {
                println!("{:>2}. {}\n    {}  [{}] pr={:.2} score={:.2}", i + 1 + (page - 1) * search::PER_PAGE, h.title, h.url, h.lang, h.pagerank, h.score);
            }
            Ok(())
        }
    }
}
