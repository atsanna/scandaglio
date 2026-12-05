# Scandaglio

Motore di ricerca generalista e multilingue scritto in Rust: crawler, indice,
ranking e interfaccia web in un solo eseguibile.

## Uso

```bash
cargo build --release
./target/release/scandaglio crawl          # scandaglia il web partendo da seeds.txt
./target/release/scandaglio index          # costruisce l'indice
./target/release/scandaglio serve          # http://127.0.0.1:8077
./target/release/scandaglio search roma    # ricerca dalla riga di comando
```

Il crawl si interrompe con Ctrl-C e riprende da dove era rimasto al lancio
successivo. Dopo un nuovo `index` va riavviato `serve`.

Opzioni principali di `crawl` (tutte con `--help`):

| Opzione | Predefinito | Significato |
|---|---|---|
| `--max-pages` | 10000 | pagine da archiviare in tutto |
| `--max-per-host` | 200 | pagine massime per sito |
| `--concurrency` | 48 | siti scaricati in parallelo |
| `--delay-ms` | 1000 | pausa minima fra due richieste allo stesso sito |
| `--max-depth` | 6 | distanza massima in link dai semi |

I dati stanno in `data/` (`--data` per cambiarla): `crawl.db` è l'archivio
SQLite del crawler, `index/` l'indice tantivy.

## Come funziona

```
seeds.txt ─► crawl ─► data/crawl.db ─► index ─► data/index ─► serve
             (robots.txt,  (pagine, link,    (PageRank,       (query, ranking,
              pause per     testo dei link)   testo dei link,  snippet, filtri)
              sito)                           duplicati)
```

| Modulo | Compito |
|---|---|
| `crawl.rs` | coda per sito con pausa fra le richieste, robots.txt con `Crawl-delay`, limite totale e per sito, URL canonici, ripresa dopo un'interruzione |
| `parse.rs` | titolo, descrizione, intestazioni, testo principale senza menu e piè di pagina, link con il loro testo, meta robots, riconoscimento della lingua, decodifica dei charset |
| `urlnorm.rs` | forma unica degli URL: niente frammenti né parametri di tracciamento, niente file binari |
| `store.rs` | archivio SQLite con un unico thread di scrittura |
| `text.rs` | tokenizzatore Unicode (UAX #29) adatto anche a cinese e giapponese, stemming in 18 lingue, simhash |
| `index.rs` | PageRank sul grafo dei link, testo dei link in arrivo, scarto dei quasi-duplicati, scrittura dell'indice |
| `search.rs` | operatori, ranking BM25 per campo corretto da PageRank e profondità dell'URL, massimo due risultati per sito in cima, snippet, «Forse cercavi», filtri per lingua e sito |
| `web.rs` | pagina iniziale, risultati, statistiche, guida, API JSON (`/api/search?q=`) |

## Ricerca

| Query | Effetto |
|---|---|
| `gatto nero` | tutte le parole |
| `"gatto nero"` | frase esatta |
| `gatto -cane` | esclude una parola |
| `gatto site:wikipedia.org` | solo un sito, sottodomini compresi |
| `gatto lang:it` | solo una lingua |

Se nessuna pagina contiene tutte le parole, compaiono quelle che ne contengono
alcune.

## Buona educazione del crawler

Si presenta come `ScandaglioBot/0.1`, rispetta `robots.txt` (anche
`Crawl-delay`, fino a 10 secondi), `noindex`/`nofollow` e i link `rel=nofollow`,
fa una sola richiesta alla volta per sito e scarica al massimo 3 MB per pagina.
