# Scandaglio

Motore di ricerca generalista e multilingue scritto in Rust: crawler, indice,
ranking e interfaccia web in un solo eseguibile.

## Uso

```bash
./dist.sh                 # compila e prepara dist/: eseguibile, scandaglio.toml, seeds.txt
cd dist
./scandaglio crawl        # scandaglia il web partendo da seeds.txt
./scandaglio index        # costruisce l'indice
./scandaglio serve        # http://127.0.0.1:8077
./scandaglio search roma  # ricerca dalla riga di comando
```

`dist/` è una cartella autosufficiente: si può spostare o copiare altrove,
eseguibile, configurazione e dati viaggiano insieme. `./dist.sh` si può
rilanciare dopo ogni modifica al codice: aggiorna solo l'eseguibile.

Il crawl si interrompe con Ctrl-C e riprende da dove era rimasto al lancio
successivo. Dopo un nuovo `index` va riavviato `serve`.

## Configurazione

Tutte le opzioni stanno in `scandaglio.toml`, commentate. Scandaglio cerca il
file **accanto al proprio eseguibile**, poi nella cartella corrente;
`--config altro.toml` ne indica un altro. I percorsi relativi scritti nel file
(`data`, `seeds`) valgono rispetto alla cartella del file, quindi i dati
restano accanto all'eseguibile. `scandaglio init` crea configurazione e semi
accanto all'eseguibile se mancano.

| Opzione | Predefinito | Significato |
|---|---|---|
| `data` | `"data"` | cartella di archivio e indice |
| `crawl.seeds` | `"seeds.txt"` | siti di partenza, uno per riga |
| `crawl.max_pages` | 10000 | pagine da archiviare in tutto |
| `crawl.max_per_host` | 200 | pagine massime per sito |
| `crawl.concurrency` | 48 | siti scaricati in parallelo |
| `crawl.delay_ms` | 1000 | pausa minima fra due richieste allo stesso sito |
| `crawl.max_depth` | 6 | distanza massima in link dai semi |
| `crawl.max_lang_share` | 0.35 | quota massima di una lingua sulle pagine archiviate (1 = nessuna) |
| `crawl.favor_langs` | `[]` | lingue da visitare per prime, per esempio `["it"]` |
| `crawl.suggest` | `[]` | siti o pagine segnalati per l'indicizzazione |
| `server.addr` | `"127.0.0.1:8077"` | indirizzo del server di ricerca |

Ogni opzione del crawl ha il suo parametro da riga di comando, che prevale sul
file: `--max-pages`, `--max-lang-share`, `--favor-langs it,fr`,
`--suggest URL` (ripetibile) e così via (`scandaglio crawl --help`).

**Quota per lingua.** Il crawler stima la lingua di un sito prima di visitarlo
(sottodominio come `it.wikipedia.org`, prefisso come `/de/`, dominio nazionale
come `.jp`, altrimenti la lingua della pagina che lo cita) e la corregge con le
pagine scaricate. Quando una lingua supera la quota, i suoi siti aspettano
finché ce ne sono in altre lingue da visitare.

**Siti segnalati.** Come una richiesta di indicizzazione: a ogni avvio del
crawl la pagina segnalata viene scaricata o riscaricata, il sito passa davanti
a tutti e se ne seguono i link interni fino a `max_per_host` pagine, senza
quota per lingua e anche a limite di pagine raggiunto.

## Come funziona

```
seeds.txt ─► crawl ─► data/crawl.db ─► index ─► data/index ─► serve
             (robots.txt,  (pagine, link,    (PageRank,       (query, ranking,
              pause per     testo dei link)   testo dei link,  snippet, filtri)
              sito)                           duplicati)
```

| Modulo | Compito |
|---|---|
| `crawl.rs` | coda per sito con pausa fra le richieste, robots.txt con `Crawl-delay`, limite totale e per sito, quota per lingua, lingue favorite, siti segnalati, URL canonici, ripresa dopo un'interruzione |
| `config.rs` | lettura di `scandaglio.toml` accanto all'eseguibile, percorsi relativi, controlli dei valori |
| `parse.rs` | titolo, descrizione, intestazioni, testo principale senza menu e piè di pagina, link con il loro testo, data di pubblicazione (meta, JSON-LD, `<time>`), meta robots, riconoscimento della lingua, decodifica dei charset |
| `urlnorm.rs` | forma unica degli URL: niente frammenti né parametri di tracciamento, niente file binari |
| `store.rs` | archivio SQLite con un unico thread di scrittura |
| `text.rs` | tokenizzatore Unicode (UAX #29) adatto anche a cinese e giapponese, stemming in 18 lingue, simhash |
| `index.rs` | PageRank sul grafo dei link, testo dei link in arrivo, scarto dei quasi-duplicati, scrittura dell'indice |
| `search.rs` | operatori in stile Google, ranking BM25 per campo corretto da PageRank, profondità dell'URL e lingua preferita, massimo due risultati per sito in cima, snippet, «Forse cercavi», ricerche correlate, pagine simili, copia cache, completamento |
| `web.rs` | pagina iniziale, risultati con Strumenti, Ricerca avanzata, Impostazioni, copia cache, statistiche, guida, API JSON |

## Ricerca

Operatori, come su Google:

| Query | Effetto |
|---|---|
| `gatto nero` | tutte le parole |
| `"gatto nero"` | frase esatta |
| `gatto OR cane` | almeno una delle parole (anche `\|`) |
| `gatto -cane` | esclude una parola |
| `intitle:gatto`, `allintitle: gatto nero` | nel titolo |
| `inurl:wiki`, `allinurl:` | nell'indirizzo |
| `intext:gatto`, `allintext:` | nel testo |
| `gatto site:wikipedia.org` | solo un sito, sottodomini compresi |
| `gatto lang:it` | solo una lingua |
| `gatto after:2024-01-01`, `before:2025` | per data di pubblicazione (anno, mese o giorno) |

Nella pagina dei risultati:

- **Strumenti**: periodo (ultima ora, 24 ore, settimana, mese, anno), lingua,
  *alla lettera* (niente forme flesse né correzioni). Il filtro per data conta
  solo le pagine che dichiarano quando sono state pubblicate.
- **Affina**: lingue e siti più presenti fra i risultati.
- **Menu ⋮** su ogni risultato: copia cache con le parole evidenziate, pagine
  simili, altri risultati dallo stesso sito.
- **Ricerche correlate**, **Forse cercavi**, completamento mentre si scrive.

Altre pagine: **Mi sento fortunato** (apre il primo risultato),
**Ricerca avanzata** (`/avanzata`), **Impostazioni** (`/impostazioni`:
risultati per pagina, apertura in una nuova scheda, lingua da favorire,
suggerimenti; restano in un cookie del browser), statistiche (`/stats`).

API: `/api/search?q=…` (stessi parametri della pagina: `p`, `t`, `lr`, `v`),
`/suggest?q=…`.

Se nessuna pagina contiene tutte le parole, compaiono quelle che ne contengono
alcune.

## Buona educazione del crawler

Si presenta come `ScandaglioBot/0.1`, rispetta `robots.txt` (anche
`Crawl-delay`, fino a 10 secondi), `noindex`/`nofollow` e i link `rel=nofollow`,
fa una sola richiesta alla volta per sito e scarica al massimo 3 MB per pagina.
