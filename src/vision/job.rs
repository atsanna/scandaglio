// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Il lavoro `scandaglio immagini`: per le immagini delle pagine indicizzate
//! (le immagini della pagina e l'anteprima og:image) calcola i vettori che
//! mancano, a bassa priorità e riusando quelli già calcolati. Le immagini si
//! scaricano con educazione: lo User-Agent del crawler, robots.txt rispettato,
//! una alla volta per sito con una pausa (quella di robots.txt se più lunga),
//! dimensione e tempo limitati. Quelle dei pacchetti Kiwix (/offline/…) si
//! leggono dal file ZIM, senza rete.

use super::model::ImageEncoder;
use super::store::{url_hash, Ref, Store, KEY_OG};
use crate::parse::Image;
use anyhow::{Context, Result};
use futures::StreamExt;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tantivy::schema::Value;
use tantivy::TantivyDocument;
use tracing::{info, warn};

/// Blocco del lavoro: uno alla volta.
pub const LOCK: &str = "immagini.lock";
/// Ogni quanto si salvano i vettori calcolati finora (il server li ricarica).
const CHECKPOINT: Duration = Duration::from_secs(15 * 60);
/// Le miniature servono solo le prime 100 immagini di una pagina (/img?k=0…99).
const MAX_KEY: usize = 100;

/// Un'immagine dell'indice e dove compare.
struct Occurrence {
    url: String,
    doc: u64,
    key: u16,
}

/// Indirizzi che vale la pena scaricare: http(s) o pacchetti Kiwix, niente SVG
/// (sono disegni vettoriali, spesso loghi e icone) né immagini incorporate.
fn usable_url(url: &str) -> bool {
    let u = url.trim();
    let path = u.split(['?', '#']).next().unwrap_or(u).to_ascii_lowercase();
    (u.starts_with("http://") || u.starts_with("https://") || u.starts_with("/offline/")) && !path.ends_with(".svg") && !path.ends_with(".svgz") && !path.ends_with(".ico")
}

/// Troppo piccola secondo le dimensioni dichiarate dalla pagina (se ci sono).
fn too_small(width: Option<u32>, height: Option<u32>, min_side: u32) -> bool {
    width.is_some_and(|w| w < min_side) || height.is_some_and(|h| h < min_side)
}

/// Le immagini di tutte le pagine dell'indice.
fn occurrences(data: &Path, min_side: u32) -> Result<Vec<Occurrence>> {
    let index = tantivy::Index::open_in_dir(data.join("index")).context("indice non trovato: lancia prima `scandaglio index`")?;
    let schema = index.schema();
    let (f_id, f_images, f_og) = (schema.get_field("id")?, schema.get_field("images")?, schema.get_field("og_image")?);
    let searcher = index.reader()?.searcher();
    let mut out = Vec::new();
    for seg in searcher.segment_readers() {
        let store = seg.get_store_reader(64)?;
        for doc in seg.doc_ids_alive() {
            let d: TantivyDocument = store.get(doc)?;
            let id = d.get_first(f_id).and_then(|v| v.as_u64()).unwrap_or(0);
            let images: Vec<Image> = d.get_first(f_images).and_then(|v| v.as_str()).and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
            for (n, img) in images.into_iter().enumerate().take(MAX_KEY) {
                if usable_url(&img.url) && !too_small(img.width, img.height, min_side) {
                    out.push(Occurrence { url: img.url, doc: id, key: n as u16 });
                }
            }
            let og = d.get_first(f_og).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if !og.is_empty() && usable_url(&og) {
                out.push(Occurrence { url: og, doc: id, key: KEY_OG });
            }
        }
    }
    Ok(out)
}

/// Esito della lettura di un'immagine.
enum Fetched {
    Bytes(u64, Vec<u8>),
    Failed(u64),
}

fn image_type_ok(ct: &str) -> bool {
    let ct = ct.to_ascii_lowercase();
    ["image/jpeg", "image/jpg", "image/png", "image/webp", "image/gif"].iter().any(|t| ct.starts_with(t))
}

/// Scarica un'immagine entro il limite di byte; None se non si può.
async fn fetch_one(client: &reqwest::Client, url: &str, max: usize) -> Option<Vec<u8>> {
    // Niente indirizzi della rete interna scritti come numero (i nomi li controlla la risoluzione).
    if !url::Url::parse(url).is_ok_and(|u| crate::netguard::url_allowed(&u)) {
        return None;
    }
    let mut resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() || resp.content_length().is_some_and(|n| n as usize > max) {
        return None;
    }
    let ct = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !image_type_ok(ct) {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > max {
            return None;
        }
    }
    Some(body)
}

/// Le immagini di un sito, una alla volta con la pausa giusta, se robots.txt le permette.
async fn fetch_host(client: reqwest::Client, origin: String, items: Vec<(u64, String)>, tx: tokio::sync::mpsc::Sender<Fetched>, stop: Arc<AtomicBool>) {
    let cfg = crate::config::current();
    let (robot, reachable) = crate::crawl::fetch_robots(client.clone(), origin.clone()).await;
    let mut pause = Duration::from_millis(cfg.images.delay_ms);
    if let Some(d) = robot.as_ref().and_then(|r| r.delay) {
        pause = pause.max(Duration::from_secs_f32(d.clamp(0.0, cfg.crawl.max_crawl_delay_secs as f32)));
    }
    let max = cfg.images.max_kb * 1024;
    let mut first = true;
    for (hash, url) in items {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        // Sito irraggiungibile o immagine vietata da robots.txt: si segna e si riprova fra images.retry_days.
        if !reachable || robot.as_ref().is_some_and(|r| !r.allowed(&url)) {
            if tx.send(Fetched::Failed(hash)).await.is_err() {
                return;
            }
            continue;
        }
        if !first {
            tokio::time::sleep(pause).await;
        }
        first = false;
        let msg = match fetch_one(&client, &url, max).await {
            Some(b) => Fetched::Bytes(hash, b),
            None => Fetched::Failed(hash),
        };
        if tx.send(msg).await.is_err() {
            return;
        }
    }
}

/// Immagini dei pacchetti Kiwix, lette dal file ZIM.
async fn read_offline(items: Vec<(u64, String)>, tx: tokio::sync::mpsc::Sender<Fetched>, stop: Arc<AtomicBool>) {
    let max = crate::config::current().images.max_kb * 1024;
    for (hash, url) in items {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let got = tokio::task::spawn_blocking(move || crate::web::offline::read_local(&url)).await.ok().flatten();
        let msg = match got {
            Some((bytes, ct)) if image_type_ok(&ct) && bytes.len() <= max => Fetched::Bytes(hash, bytes),
            _ => Fetched::Failed(hash),
        };
        if tx.send(msg).await.is_err() {
            return;
        }
    }
}

/// Decodifica un'immagine (solo JPEG, PNG, WebP e GIF, con limiti di memoria);
/// None se non si legge o se è più piccola di `min_side` pixel su un lato.
pub fn decode(bytes: &[u8], min_side: u32) -> Option<image::DynamicImage> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    if !matches!(r.format(), Some(image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP | image::ImageFormat::Gif)) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(256 << 20);
    r.limits(limits);
    let img = r.decode().ok()?;
    (img.width() >= min_side && img.height() >= min_side).then_some(img)
}

/// Dove gira il modello: scheda grafica se la configurazione e la variante CUDA
/// lo permettono (con un lotto più grande), altrimenti il processore.
fn load_encoder(data: &Path, model: &str, cpu_batch: usize) -> Result<(ImageEncoder, usize)> {
    match crate::gpu::plan(&crate::gpu::detect(), cfg!(feature = "cuda")) {
        crate::gpu::Plan::Gpu { index, name, .. } => match ImageEncoder::load(data, model, Some(index)) {
            Ok(m) => {
                info!("vettori delle immagini sulla scheda grafica {index}: {name}");
                return Ok((m, 32));
            }
            Err(e) => warn!("scheda grafica non usabile ({e}): uso il processore"),
        },
        crate::gpu::Plan::Cpu { why } => info!("vettori delle immagini sul processore ({why})"),
    }
    Ok((ImageEncoder::load(data, model, None)?, cpu_batch.max(1)))
}

/// Sito di un'immagine, per la pausa e i turni ("offline" per i pacchetti Kiwix).
fn site_of(url: &str) -> String {
    if url.starts_with("/offline/") {
        return "offline".into();
    }
    url::Url::parse(url).ok().map(|u| u.origin().ascii_serialization()).unwrap_or_default()
}

/// Al massimo `max` immagini prese a turno dai siti, nell'ordine in cui compaiono.
fn round_robin(todo: Vec<(u64, String)>, max: usize) -> Vec<(u64, String)> {
    let mut order: Vec<String> = Vec::new();
    let mut by_site: HashMap<String, std::collections::VecDeque<(u64, String)>> = HashMap::new();
    for item in todo {
        let site = site_of(&item.1);
        if !by_site.contains_key(&site) {
            order.push(site.clone());
        }
        by_site.entry(site).or_default().push_back(item);
    }
    let mut out = Vec::with_capacity(max);
    while out.len() < max {
        let before = out.len();
        for site in &order {
            if out.len() >= max {
                break;
            }
            if let Some(item) = by_site.get_mut(site).and_then(|q| q.pop_front()) {
                out.push(item);
            }
        }
        if out.len() == before {
            break;
        }
    }
    out
}

/// Contatori del lavoro, per il riepilogo.
#[derive(Default)]
pub struct Summary {
    pub reused: usize,
    pub computed: usize,
    pub failed: usize,
    pub left: usize,
}

impl Summary {
    pub fn describe(&self) -> String {
        format!("{} riusati, {} calcolati, {} immagini non leggibili, {} rimaste per la prossima volta", self.reused, self.computed, self.failed, self.left)
    }
}

/// Le posizioni delle sole immagini con il vettore.
fn refs_for(store: &mut Store, occ: &[Occurrence]) -> Vec<Ref> {
    occ.iter().map(|o| Ref { hash: url_hash(&o.url), doc: o.doc, key: o.key }).filter(|r| store.contains(r.hash)).collect()
}

/// Il lavoro completo. `stop` si accende con Ctrl-C (o dall'amministrazione):
/// si smette di scaricare, si salva ciò che è pronto e si esce in ordine.
pub async fn run(data: &Path) -> Result<Summary> {
    let cfg = crate::config::current();
    let ic = cfg.images.clone();
    anyhow::ensure!(super::model::is_present(data, &ic.model), "modello immagini assente: lancia prima `scandaglio modello immagini`");
    let _lock = crate::lock::Lock::take(data, LOCK, "vettori delle immagini")?;
    crate::semantic::lower_priority();
    crate::web::offline::set_data(data);
    let dim = super::model::dim(data, &ic.model)?;

    let d = data.to_path_buf();
    let min_side = ic.min_side;
    let occ = tokio::task::spawn_blocking(move || occurrences(&d, min_side)).await??;

    // Si riparte dall'archivio di prima, se è dello stesso modello.
    let mut old = Store::load(data).unwrap_or_else(|e| {
        warn!("archivio dei vettori delle immagini illeggibile, si ricomincia: {e:#}");
        None
    });
    if old.as_ref().is_some_and(|o| o.model != ic.model || o.dim != dim) {
        info!("modello delle immagini cambiato: tutti i vettori si ricalcolano");
        old = None;
    }
    let mut store = Store::new(&ic.model, dim);
    let mut summary = Summary::default();
    let now = chrono::Utc::now().timestamp();
    let retry = ic.retry_days as i64 * 86_400;
    let mut todo: Vec<(u64, String)> = Vec::new();
    let mut seen = HashSet::new();
    for o in &occ {
        let h = url_hash(&o.url);
        if !seen.insert(h) {
            continue;
        }
        if let Some(v) = old.as_mut().and_then(|s| s.get(h).map(<[_]>::to_vec)) {
            store.push_f16(h, &v);
            summary.reused += 1;
        } else if let Some(&t) = old.as_ref().and_then(|s| s.failed.get(&h)).filter(|t| now - **t < retry) {
            store.failed.insert(h, t);
        } else {
            todo.push((h, o.url.clone()));
        }
    }
    drop(old);
    if ic.max_per_run > 0 && todo.len() > ic.max_per_run {
        summary.left = todo.len() - ic.max_per_run;
        // Un po' da ogni sito, a turno: un sito con migliaia di immagini (una al
        // secondo) non occupa da solo tutta l'esecuzione.
        todo = round_robin(todo, ic.max_per_run);
    }
    info!("immagini nell'indice: {} distinte; vettori: {} riusati, {} da calcolare", seen.len(), summary.reused, todo.len());
    if todo.is_empty() {
        let refs = refs_for(&mut store, &occ);
        store.set_refs(refs);
        store.save(data)?;
        return Ok(summary);
    }

    // Arresto ordinato con Ctrl-C (l'amministrazione manda lo stesso segnale).
    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = stop.clone();
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                warn!("arresto richiesto: salvo i vettori pronti ed esco");
                stop.store(true, Ordering::Relaxed);
            }
        });
    }

    // Lettori (rete e file ZIM) → canale → modello, su un thread a parte.
    let (tx, rx) = tokio::sync::mpsc::channel::<Fetched>(64);
    let total = todo.len();
    let encoder = {
        let (data, model, stop) = (data.to_path_buf(), ic.model.clone(), stop.clone());
        let occ_refs: Vec<(u64, u64, u16)> = occ.iter().map(|o| (url_hash(&o.url), o.doc, o.key)).collect();
        let (batch, min_side) = (ic.batch, ic.min_side);
        std::thread::spawn(move || encode_loop(&data, &model, batch, min_side, store, rx, occ_refs, total, stop))
    };
    let client = crate::netguard::guard(reqwest::Client::builder())
        .user_agent(crate::crawl::user_agent())
        .timeout(Duration::from_secs(cfg.crawl.timeout_secs.clamp(5, 60)))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::custom(|a| if a.previous().len() >= 5 || !crate::netguard::url_allowed(a.url()) { a.stop() } else { a.follow() }))
        .default_headers(std::iter::once((reqwest::header::ACCEPT, reqwest::header::HeaderValue::from_static("image/webp,image/png,image/jpeg,image/gif;q=0.9,*/*;q=0.1"))).collect())
        .build()?;
    let mut by_host: HashMap<String, Vec<(u64, String)>> = HashMap::new();
    let mut offline = Vec::new();
    for (h, url) in todo {
        if url.starts_with("/offline/") {
            offline.push((h, url));
            continue;
        }
        match url::Url::parse(&url) {
            Ok(u) if u.host_str().is_some() => by_host.entry(u.origin().ascii_serialization()).or_default().push((h, url)),
            _ => {
                let _ = tx.send(Fetched::Failed(h)).await;
            }
        }
    }
    info!("immagini da scaricare da {} siti, {} dai pacchetti Kiwix", by_host.len(), offline.len());
    let off = tokio::spawn(read_offline(offline, tx.clone(), stop.clone()));
    futures::stream::iter(by_host)
        .for_each_concurrent(ic.concurrency.max(1), |(origin, items)| fetch_host(client.clone(), origin, items, tx.clone(), stop.clone()))
        .await;
    let _ = off.await;
    drop(tx);
    let (computed, failed) = tokio::task::spawn_blocking(move || encoder.join()).await?.map_err(|_| anyhow::anyhow!("calcolo dei vettori delle immagini interrotto"))??;
    summary.computed = computed;
    summary.failed = failed;
    Ok(summary)
}

/// Decodifica, prepara e trasforma in vettori le immagini che arrivano, a lotti;
/// salva ogni CHECKPOINT e alla fine. Restituisce quante calcolate e quante fallite.
#[allow(clippy::too_many_arguments)]
fn encode_loop(
    data: &Path,
    model: &str,
    batch: usize,
    min_side: u32,
    mut store: Store,
    mut rx: tokio::sync::mpsc::Receiver<Fetched>,
    occ: Vec<(u64, u64, u16)>,
    total: usize,
    stop: Arc<AtomicBool>,
) -> Result<(usize, usize)> {
    use rayon::prelude::*;
    let (enc, batch) = load_encoder(data, model, batch)?;
    let now = || chrono::Utc::now().timestamp();
    let (started, mut saved) = (Instant::now(), Instant::now());
    let mut done = 0usize;
    let (mut computed, mut failed) = (0usize, 0usize);
    let mut pending: Vec<(u64, Vec<u8>)> = Vec::with_capacity(batch);
    let save = |store: &mut Store| -> Result<()> {
        let refs: Vec<Ref> = occ.iter().map(|&(hash, doc, key)| Ref { hash, doc, key }).filter(|r| store.contains(r.hash)).collect();
        store.set_refs(refs);
        store.save(data)
    };
    let mut last_log = 0usize;
    loop {
        let msg = rx.blocking_recv();
        let finished = msg.is_none();
        match msg {
            Some(Fetched::Bytes(h, b)) => pending.push((h, b)),
            Some(Fetched::Failed(h)) => {
                store.failed.insert(h, now());
                failed += 1;
                done += 1;
            }
            None => {}
        }
        if pending.len() >= batch || (finished && !pending.is_empty()) {
            let items = std::mem::take(&mut pending);
            let prepared: Vec<(u64, Option<Vec<f32>>)> = items.par_iter().map(|(h, b)| (*h, decode(b, min_side).map(|img| enc.prepare(&img)))).collect();
            let (ok, bad): (Vec<_>, Vec<_>) = prepared.into_iter().partition(|(_, p)| p.is_some());
            for (h, _) in &bad {
                store.failed.insert(*h, now());
            }
            failed += bad.len();
            let hashes: Vec<u64> = ok.iter().map(|(h, _)| *h).collect();
            let pixels: Vec<Vec<f32>> = ok.into_iter().filter_map(|(_, p)| p).collect();
            match enc.embed(&pixels) {
                Ok(vs) => {
                    for (h, v) in hashes.iter().zip(vs) {
                        store.push(*h, &v);
                    }
                    computed += hashes.len();
                }
                Err(e) => {
                    warn!("vettori di un lotto di immagini non calcolati: {e:#}");
                    for h in &hashes {
                        store.failed.insert(*h, now());
                    }
                    failed += hashes.len();
                }
            }
            done += items.len();
        }
        let d = done;
        if d >= last_log + 200 || (finished && d > last_log) {
            last_log = d;
            let rate = d as f64 / started.elapsed().as_secs_f64().max(0.1);
            let left = total.saturating_sub(d) as f64 / rate.max(0.001);
            info!("immagini: {d}/{total} ({computed} vettori, {failed} non leggibili; {rate:.1} al secondo, fine fra circa {:.0} minuti)", left / 60.0);
        }
        if !finished && saved.elapsed() >= CHECKPOINT {
            save(&mut store)?;
            saved = Instant::now();
        }
        if finished {
            break;
        }
    }
    save(&mut store)?;
    info!("archivio: {} immagini con il vettore, {} non leggibili", store.len(), store.failed.len());
    if stop.load(Ordering::Relaxed) {
        info!("lavoro interrotto: i vettori calcolati finora sono salvati, il resto alla prossima volta");
    }
    Ok((computed, failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indirizzi_e_dimensioni() {
        assert!(usable_url("https://a.it/foto.jpg?w=800"));
        assert!(usable_url("/offline/wikipedia_it/I/Gatto.webp"));
        assert!(!usable_url("https://a.it/logo.SVG"));
        assert!(!usable_url("data:image/png;base64,AAAA"));
        assert!(!usable_url("ftp://a.it/x.jpg"));
        assert!(too_small(Some(32), None, 100) && too_small(None, Some(16), 100));
        assert!(!too_small(None, None, 100) && !too_small(Some(400), Some(300), 100));
        assert!(image_type_ok("image/jpeg; charset=binary") && !image_type_ok("image/svg+xml") && !image_type_ok("text/html"));
    }

    #[test]
    fn un_po_da_ogni_sito() {
        let item = |h: u64, u: &str| (h, u.to_string());
        let todo = vec![item(1, "https://a.it/1.jpg"), item(2, "https://a.it/2.jpg"), item(3, "https://a.it/3.jpg"), item(4, "https://b.it/1.jpg"), item(5, "/offline/wp/I/x.webp")];
        let got: Vec<u64> = round_robin(todo.clone(), 4).into_iter().map(|x| x.0).collect();
        assert_eq!(got, vec![1, 4, 5, 2]);
        assert_eq!(round_robin(todo, 10).len(), 5);
    }

    #[test]
    fn decodifica_con_limiti() {
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(200, 150, image::Rgb([10, 20, 30])))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let img = decode(&png, 100).unwrap();
        assert_eq!((img.width(), img.height()), (200, 150));
        // Più piccola del lato minimo: scartata; non un'immagine: scartata.
        assert!(decode(&png, 160).is_none());
        assert!(decode(b"<svg xmlns='http://www.w3.org/2000/svg'></svg>", 1).is_none());
    }
}
