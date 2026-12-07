// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Scandaglio: motore di ricerca generalista e multilingue.
//!
//!   scandaglio crawl    scandaglia il web a partire da seeds.txt
//!   scandaglio index    costruisce l'indice (PageRank, testo dei link, duplicati)
//!   scandaglio serve    avvia il server di ricerca
//!   scandaglio search   cerca dalla riga di comando
//!   scandaglio valuta   misura l'ordinamento sull'insieme di prova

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
#[command(name = "scandaglio", about = "Motore di ricerca generalista in Rust")]
struct Cli {
    /// File di configurazione
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Cartella dei dati (archivio del crawler e indice)
    #[arg(long, global = true)]
    data: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Scandaglia il web partendo dai semi (opzioni predefinite in scandaglio.toml)
    Crawl {
        /// File con un URL di partenza per riga
        #[arg(long)]
        seeds: Option<PathBuf>,
        /// Numero massimo di pagine da archiviare
        #[arg(long)]
        max_pages: Option<usize>,
        /// Numero massimo di pagine per sito
        #[arg(long)]
        max_per_host: Option<usize>,
        /// Siti scaricati in parallelo
        #[arg(long)]
        concurrency: Option<usize>,
        /// Pausa minima fra due richieste allo stesso sito (millisecondi)
        #[arg(long)]
        delay_ms: Option<u64>,
        /// Distanza massima in link dai semi
        #[arg(long)]
        max_depth: Option<u32>,
        /// Quota massima di una lingua sulle pagine archiviate (0-1, 1 = nessuna)
        #[arg(long)]
        max_lang_share: Option<f64>,
        /// Lingue da visitare per prime, separate da virgole (it,fr)
        #[arg(long, value_delimiter = ',')]
        favor_langs: Option<Vec<String>>,
        /// Siti o pagine da segnalare, in aggiunta a quelli del file (ripetibile)
        #[arg(long)]
        suggest: Vec<String>,
    },
    /// Ricontrolla le pagine vecchie, legge i feed, toglie le pagine e i siti spariti
    Aggiorna,
    /// Crea scandaglio.toml e seeds.txt accanto all'eseguibile (o nella cartella indicata), se mancano
    Init {
        /// Cartella in cui crearli (per esempio quella dei dati di un container)
        #[arg(long)]
        cartella: Option<PathBuf>,
    },
    /// Scarica o aggiorna le liste: siti per adulti per SafeSearch (UT1) e tracker di terze parti (EasyPrivacy)
    Liste {
        /// Solo una lista: safesearch o tracker (predefinito: tutte)
        quale: Option<String>,
    },
    /// Comprime il testo delle pagine già archiviate e recupera spazio
    Compatta,
    /// Importa pagine da Common Crawl: percorso o indirizzo di un file WET, "ultimo" o "tutti"
    Importa {
        sorgente: String,
        /// Pagine massime in archivio (predefinito: crawl.max_pages)
        #[arg(long)]
        max_pages: Option<usize>,
    },
    /// Backup di archivio, impostazioni, configurazione e file di stato in backup.dir (con --completo anche l'indice)
    Backup {
        /// Anche indice, vettori, qualità e siti simili (predefinito: backup.full)
        #[arg(long)]
        completo: bool,
    },
    /// Verifica un backup e, con --si, lo ripristina (i file attuali restano da parte)
    Ripristina {
        file: PathBuf,
        /// Ripristina davvero (senza: solo verifica)
        #[arg(long)]
        si: bool,
    },
    /// Importa i pacchetti di Kiwix scelti (Wikipedia e altri progetti Wikimedia) e toglie quelli non più scelti
    Kiwix,
    /// Imposta (o cambia) la password dell'amministrazione; ne salva solo l'impronta
    Password {
        /// Toglie la password (l'amministrazione torna aperta, solo su indirizzi locali)
        #[arg(long)]
        rimuovi: bool,
    },
    /// Scarica o aggiorna i dati delle mappe: tile, luoghi, file (senza argomento: tutto)
    Mappe {
        /// Solo una parte: tile, satellite, terreno, indirizzi, luoghi o file
        parte: Option<String>,
        /// Riscarica anche i pacchetti già presenti
        #[arg(long)]
        rifai: bool,
    },
    /// Server MCP su stdin/stdout, per Claude e altri assistenti (ricerca e configurazione)
    Mcp,
    /// Copia i cataloghi delle lingue in lang/, accanto alla configurazione, per tradurli o correggerli
    Lingue,
    /// Calcola i vettori semantici delle pagine nuove o cambiate (a bassa priorità)
    Vettori,
    /// Calcola i vettori delle immagini nuove per cercarle per contenuto (images.enabled; a bassa priorità)
    Immagini,
    /// Calcola i punteggi di qualità dei testi dai vettori semantici (pochi secondi)
    Qualita {
        /// Invece di calcolare: addestra una testa su questo file JSONL (righe con "text", "score" da 0 a 5, "lang")
        #[arg(long)]
        addestra: Option<PathBuf>,
        /// Con --addestra: misura la testa anche su questo insieme di prova (stesso formato)
        #[arg(long)]
        prova: Option<PathBuf>,
        /// Con --addestra: dove scrivere la testa (predefinito: data/models/qualita.json)
        #[arg(long)]
        uscita: Option<PathBuf>,
    },
    /// Scarica i modelli: semantico (multilingual-e5-small, circa 470 MB), il reranker se acceso, la lingua (fastText lid.176, circa 1 MB), le immagini se accese (SigLIP 2, circa 1,5 GB)
    Modello {
        /// Solo uno: semantico, reranker, lingua o immagini (senza: il semantico, il reranker se rerank.enabled, la lingua se crawl.lang_model non è "whatlang", le immagini se images.enabled)
        quale: Option<String>,
    },
    /// Costruisce l'indice dall'archivio del crawler
    Index {
        /// Solo le pagine nuove o riscaricate, senza ricostruire tutto
        #[arg(long)]
        nuove: bool,
    },
    /// Avvia il server di ricerca
    Serve {
        #[arg(long)]
        addr: Option<String>,
    },
    /// Avvia il servizio di amministrazione (solo indirizzi locali)
    Admin {
        #[arg(long)]
        addr: Option<String>,
    },
    /// Cerca dalla riga di comando
    Search {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        query: Vec<String>,
        #[arg(long, default_value_t = 1)]
        page: usize,
        /// Profilo di ordinamento (chiave, da data/profili.toml), prima della ricerca
        #[arg(long)]
        profilo: Option<String>,
    },
    /// Misura l'ordinamento sull'insieme di prova (data/valutazione.toml) e salva l'esecuzione
    Valuta {
        /// Configurazione da confrontare, ripetibile: "nome: sezione.chiave=valore …" (senza: eval.variants)
        #[arg(long = "variante")]
        variants: Vec<String>,
        /// Solo le ricerche che contengono questo testo
        #[arg(long)]
        solo: Option<String>,
        /// Non salvare l'esecuzione in data/valutazione/
        #[arg(long)]
        senza_salvare: bool,
        /// Controlla solo che i risultati attesi siano nell'indice
        #[arg(long)]
        verifica: bool,
        /// Profilo di ordinamento da applicare a tutte le configurazioni (chiave, da data/profili.toml)
        #[arg(long)]
        profilo: Option<String>,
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
        // I registri vanno su stderr: stdout serve al server MCP per i messaggi.
        .with_writer(std::io::stderr)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .init();
    let cli = Cli::parse();
    if let Cmd::Init { cartella } = &cli.cmd {
        return init(cartella.clone());
    }
    // Configurazione: quella indicata, altrimenti accanto all'eseguibile, poi qui.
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
    if !matches!(cli.cmd, Cmd::Search { .. } | Cmd::Valuta { .. }) {
        match &config_path {
            Some(p) => tracing::info!("configurazione: {}", p.display()),
            None => tracing::info!("nessun {}: valori predefiniti", config::FILE_NAME),
        }
        tracing::info!("dati: {}", data.display());
    }
    config::set_current(cfg.clone());
    // I lavori che scrivono nell'archivio o nell'indice girano uno alla volta.
    let _writer = match &cli.cmd {
        Cmd::Crawl { .. } | Cmd::Aggiorna | Cmd::Importa { .. } | Cmd::Kiwix | Cmd::Compatta | Cmd::Index { .. } | Cmd::Ripristina { si: true, .. } => {
            Some(lock::Lock::take(&data, lock::WRITER, "lavoro rifiutato")?)
        }
        _ => None,
    };
    // Con crawl.lang_model = "fasttext" il modello della lingua serve ai lavori che leggono le pagine.
    if matches!(cli.cmd, Cmd::Crawl { .. } | Cmd::Aggiorna | Cmd::Kiwix) {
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
        Cmd::Aggiorna => crawl::run(crawl_config(&cfg, data, true)?).await,
        Cmd::Importa { sorgente, max_pages } => import::run(&data, &sorgente, max_pages.unwrap_or(cfg.crawl.max_pages)).await,
        Cmd::Kiwix => kiwix::run(&data).await,
        Cmd::Backup { completo } => {
            let _lock = lock::Lock::take(&data, "backup.lock", "backup")?;
            let (data, base, cfg_file) = (data.clone(), base.clone(), config_path.clone());
            let full = completo || cfg.backup.full;
            tokio::task::spawn_blocking(move || backup::create(&data, &base, cfg_file.as_deref(), &backup::dir(&base), full).map(|_| ())).await?
        }
        Cmd::Ripristina { file, si } => {
            let (data, base) = (data.clone(), base.clone());
            tokio::task::spawn_blocking(move || backup::restore(&data, &base, &file, si)).await?
        }
        Cmd::Compatta => {
            let (n, trimmed) = store::compact(&data.join("crawl.db"), cfg.crawl.queue_per_host, cfg.crawl.max_frontier)?;
            tracing::info!("compresse {n} pagine, tolti {trimmed} indirizzi in coda oltre il necessario");
            Ok(())
        }
        Cmd::Modello { quale } => {
            let (sem, rer, lid, img) = match quale.as_deref() {
                None => (true, cfg.rerank.enabled, cfg.crawl.lang_model != "whatlang", cfg.images.enabled),
                Some("semantico") => (true, false, false, false),
                Some("reranker") => (false, true, false, false),
                Some("lingua") => (false, false, true, false),
                Some("immagini") => (false, false, false, true),
                Some(x) => anyhow::bail!("modello sconosciuto «{x}»: semantico, reranker, lingua o immagini"),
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
        Cmd::Liste { quale } => lists::update(&data, quale.as_deref()).await,
        Cmd::Index { nuove } => {
            let semantic = cfg.semantic.enabled && semantic::download::is_present(&data);
            // Senza un indice già costruito (installazione nuova) si fa la ricostruzione completa.
            if nuove && data.join("index").join(index::BUILD_INFO).exists() {
                tokio::task::spawn_blocking(move || index::add_new(&data)).await??;
            } else {
                tokio::task::spawn_blocking(move || index::build(&data)).await??;
            }
            if semantic {
                tracing::info!("per la ricerca semantica: scandaglio vettori (calcola solo le pagine nuove o cambiate)");
            }
            Ok(())
        }
        Cmd::Password { rimuovi } => admin::auth::set_from_terminal(&data, rimuovi),
        Cmd::Mappe { parte, rifai } => {
            let _lock = lock::Lock::take(&data, "mappe.lock", "scaricamento delle mappe")?;
            maps::download(&data, parte.as_deref(), rifai).await
        }
        Cmd::Mcp => {
            let path = config_path.clone();
            tokio::task::spawn_blocking(move || mcp::serve(&data, path)).await?
        }
        Cmd::Lingue => {
            for p in i18n::export(&base.join("lang"))? {
                println!("creato: {}", p.display());
            }
            println!("lingue disponibili: {}", i18n::available().iter().map(|(c, n)| format!("{c} ({n})")).collect::<Vec<_>>().join(", "));
            Ok(())
        }
        Cmd::Vettori => {
            anyhow::ensure!(cfg.semantic.enabled, "ricerca semantica spenta (semantic.enabled = false)");
            let n = tokio::task::spawn_blocking(move || semantic::compute(&data)).await??;
            tracing::info!("vettori calcolati: {n}");
            Ok(())
        }
        Cmd::Immagini => {
            anyhow::ensure!(cfg.images.enabled, "immagini cercate per contenuto spente (images.enabled = false)");
            let s = vision::job::run(&data).await?;
            tracing::info!("vettori delle immagini: {}", s.describe());
            Ok(())
        }
        Cmd::Qualita { addestra: Some(input), prova, uscita } => {
            let out = uscita.unwrap_or_else(|| data.join("models").join("qualita.json"));
            if let Some(dir) = out.parent() {
                std::fs::create_dir_all(dir)?;
            }
            tokio::task::spawn_blocking(move || quality::train::train(&data, &input, prova.as_deref(), &out)).await?
        }
        Cmd::Qualita { .. } => {
            let s = tokio::task::spawn_blocking(move || quality::run(&data)).await??;
            tracing::info!("qualità dei testi: {}", s.describe());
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
        Cmd::Valuta { variants, solo, senza_salvare, verifica, profilo } => {
            // Le varianti cambiano solo alcuni valori del file di configurazione in uso.
            let text = config_path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
            let opts = eval::Options { only: solo, save: !senza_salvare, check_only: verifica, profile: profilo };
            tokio::task::spawn_blocking(move || eval::command(&data, &text, &variants, &opts)).await?
        }
        Cmd::Search { query, page, profilo } => {
            let mut engine = search::Engine::open(&data.join("index"))?;
            // Come il server pubblico: semantica se accesa, pesi dei siti, reranker secondo [rerank].
            engine.set_semantic(cfg.semantic.enabled.then(|| search::Semantic::load(&data)).flatten());
            engine.set_visual(search::Visual::load(&data));
            engine.set_boosts(search::Boosts::load(&data).unwrap_or_default());
            engine.warm_up();
            let profile = match profilo.as_deref() {
                Some(k) => Some(std::sync::Arc::new(profiles::Active::new(std::sync::Arc::new(profiles::store::find(&data, k)?), &cfg)?)),
                None => None,
            };
            let opts = search::SearchOptions { page, profile, ..Default::default() };
            let r = engine.search(&query.join(" "), &opts)?;
            println!("{} risultati in {:.1} ms", r.total, r.took_ms);
            if let Some(s) = &r.suggestion {
                println!("Forse cercavi: {s}");
            }
            for (i, h) in r.hits.iter().enumerate() {
                let q = h.quality.map(|q| format!(" qualità={q:.1}")).unwrap_or_default();
                println!("{:>2}. {}\n    {}  [{}] pr={:.2} punteggio={:.2}{q}", i + 1 + (page - 1) * r.per_page, h.title, h.url, h.lang, h.pagerank, h.score);
            }
            if !r.related.is_empty() {
                println!("Ricerche correlate: {}", r.related.join(" · "));
            }
            Ok(())
        }
    }
}

/// Crea configurazione e semi accanto all'eseguibile, senza toccare quelli esistenti.
fn init(cartella: Option<PathBuf>) -> Result<()> {
    let dir = match cartella {
        Some(d) => {
            std::fs::create_dir_all(&d)?;
            d
        }
        None => config::exe_dir().context("cartella dell'eseguibile non trovata")?,
    };
    for (name, text) in [(config::FILE_NAME, config::TEMPLATE), ("seeds.txt", config::SEEDS_TEMPLATE)] {
        let path = dir.join(name);
        if path.exists() {
            println!("esiste già, lasciato com'è: {}", path.display());
        } else {
            std::fs::write(&path, text).with_context(|| format!("scrittura di {}", path.display()))?;
            println!("creato: {}", path.display());
        }
    }
    println!("i dati andranno in: {}", dir.join("data").display());
    Ok(())
}

/// Opzioni del crawler dalla configurazione; `refresh` per l'aggiornamento.
fn crawl_config(cfg: &config::Config, data: PathBuf, refresh: bool) -> Result<crawl::CrawlConfig> {
    let c = &cfg.crawl;
    let seeds = if refresh {
        vec![]
    } else {
        std::fs::read_to_string(&c.seeds)
            .with_context(|| format!("lettura di {}", c.seeds.display()))?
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
