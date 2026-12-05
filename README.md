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

`./scandaglio aggiorna` ricontrolla le pagine scaricate da più giorni (chiede al
server solo se sono cambiate), legge i feed RSS e Atom per le novità e fa
pulizia: una pagina che risponde 404 o 410 esce subito dall'archivio, una che
non risponde dopo 3 tentativi falliti distanziati di almeno 24 ore, un sito
intero irraggiungibile dopo 3 tentativi. Le soglie stanno nella sezione
`[refresh]` della configurazione; l'amministrazione mostra pagine e siti in
osservazione e le rimozioni, e permette di togliere o tenere a mano.

Oltre alle pagine web il crawler indicizza documenti PDF, Word (DOCX) e
OpenDocument (ODT), e legge le sitemap dichiarate nel robots.txt di ogni sito.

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

## Amministrazione

Un servizio a parte, che non va esposto all'esterno:

```bash
./scandaglio admin        # http://127.0.0.1:8078
```

Ascolta solo su indirizzi locali (per un indirizzo diverso serve
`admin.allow_remote = true`); per usarla da un altro computer meglio un tunnel
SSH o una VPN. Il server pubblico non ha nessuna pagina di amministrazione: i
due servizi si parlano solo attraverso i file nella cartella dei dati.

| Pagina | Cosa fa |
|---|---|
| Panoramica | pagine, siti, lingue, dimensione dell'indice, ultima costruzione, stato dell'archivio, esecuzioni del crawler |
| Siti | pagine archiviate e indicizzate, PageRank medio e peso di ogni sito; dettaglio con le pagine |
| Pesi dei siti | promuove (peso > 1), retrocede (< 1) o esclude (0) un sito e i suoi sottodomini; anteprima della stessa ricerca senza e con i pesi |
| Segnalazioni | approva o rifiuta i siti segnalati dal pubblico («Segnala un sito») o ne aggiunge |
| Crawl e indice | avvia un crawl (anche seguito dall'indice) o la sola indicizzazione, lo ferma, ne mostra il registro |

Il server pubblico applica pesi nuovi e carica un indice ricostruito da solo,
entro 5 secondi, senza riavvio. Pesi e segnalazioni stanno in
`data/settings.db`, i registri dei lavori in `data/logs/`.

## Come funziona

```
seeds.txt ─► crawl ─► data/crawl.db ─► index ─► data/index ─► serve
             (robots.txt,  (pagine, link,    (PageRank,       (query, ranking,
              pause per     testo dei link)   testo dei link,  snippet, filtri)
              sito)                           duplicati)
```

| Modulo | Compito |
|---|---|
| `crawl/` | `run` ciclo principale, `setup` ripresa e segnalati, `refresh` aggiornamento, `feeds`, `sitemap`, `scheduler` scelta del prossimo sito (quote per lingua, segnalati), `host` stato dei siti, `fetch` richieste HTTP e robots.txt, `handle` pagine scaricate |
| `parse/` | estrazione: `extract` testo senza contorno, `dates` date, `decode` charset, `rich` schema.org, `media` immagini e feed, `documents` PDF/DOCX/ODT |
| `index/` | costruzione dell'indice: `docs` pagine, `graph` link e PageRank, `dedup` quasi-duplicati, `write` scrittura, `schema` campi |
| `search/` | motore: `query` operatori, `build` query tantivy, `run` ricerca, `assemble` pagina dei risultati, `spell` correzioni e completamento, `open` apertura |
| `web/` | server pubblico: una pagina per file, `style.css` e gli script `.js` inclusi nell'eseguibile |
| `text/` | tokenizzatore Unicode, stemming in 18 lingue, nomi delle lingue, simhash |
| `admin/` | servizio di amministrazione: una pagina per file, `admin.css` |
| `cleanup.rs` | pulizia: pagine sparite, pagine e siti irraggiungibili |
| `config.rs`, `store.rs`, `settings.rs`, `urlnorm.rs` | configurazione, archivio SQLite del crawler, pesi e segnalazioni, normalizzazione degli URL |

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
| `gatto -site:esempio.it` | esclude un sito |
| `"il * di roma"` | frase con una parola qualsiasi al posto di `*` |
| `olimpiadi 2020..2024` | uno qualsiasi dei numeri dell'intervallo |
| `define:entropia` | la frase che definisce la parola |
| `relazione filetype:pdf` | solo un tipo di documento |

Le parole trovano anche i loro sinonimi più comuni (auto/automobile,
UE/Unione europea…), salvo in modalità *alla lettera*. Le pagine scadenti
(quasi vuote, fatte solo di link, piene di parole ripetute, pagine di errore)
scendono nella classifica. **SafeSearch**, attivo di default e disattivabile
nelle Impostazioni, nasconde i siti della lista UT1 dei siti per adulti:
`scandaglio liste` la scarica (o la aggiorna dall'amministrazione).

Nella pagina dei risultati:

- **Strumenti**: periodo (ultima ora, 24 ore, settimana, mese, anno), lingua,
  *alla lettera* (niente forme flesse né correzioni). Il filtro per data conta
  solo le pagine che dichiarano quando sono state pubblicate.
- **Affina**: lingue e siti più presenti fra i risultati.
- **Menu ⋮** su ogni risultato: copia cache con le parole evidenziate, pagine
  simili, altri risultati dallo stesso sito.
- **Ricerche correlate**, **Forse cercavi**, completamento mentre si scrive.

In cima ai risultati, quando serve:

- **Risposte immediate**: calcoli (`2+2*3`, `15% di 80`, `sqrt(16)`),
  conversioni (`10 km in miglia`, `100 °F in °C`, `5 GB in MB`), ora nelle
  città (`che ore sono a Tokyo`). Tutto in locale.
- **Snippet in evidenza**: per le domande, la frase dei primi risultati che
  risponde meglio.
- **Risultati arricchiti** da schema.org: stelle e recensioni, ricette (tempo,
  porzioni), eventi (data, luogo), prodotti (prezzo), FAQ espandibili, video.
- **Sitelink**: sotto la pagina principale di un sito, le sue altre pagine
  pertinenti.
- **Le persone hanno chiesto anche**: domande dalle FAQ e dalle intestazioni
  dei primi risultati, con la risposta.
- **Scheda informativa** a lato: il riassunto della voce di Wikipedia con lo
  stesso titolo della ricerca, se è nell'indice, nella lingua preferita.

**Schede** sotto la casella di ricerca: Tutti, **Immagini** (dal testo
alternativo e dalle didascalie), **Notizie** (pagine pubblicate negli ultimi 90
giorni, le più recenti prima) e **Video** (dai dati schema.org). Le immagini
passano dal nostro server, così chi cerca non viene contattato dai siti
d'origine; il server scarica solo immagini presenti nell'indice e mai SVG.

**Ricerca semantica.** Con il modello multilingual-e5-small (`scandaglio
modello`, circa 470 MB, gira in locale) ogni pagina ha un vettore che ne
rappresenta il significato: i risultati vengono riordinati tenendone conto, e
quando nessuna pagina contiene le parole cercate compaiono pagine dal
significato affine. I vettori si calcolano all'indicizzazione e si riusano per
le pagine non cambiate. Si spegne con `[semantic] enabled = false`.

**Risposta AI** (spenta di default, sezione `[ai]`): un riassunto dei primi
cinque risultati con le fonti citate, da Claude (API Anthropic, con ripiego
automatico su un altro modello se Claude rifiuta) o da qualsiasi modello con
API compatibile OpenAI, anche locale (Ollama, llama.cpp, LM Studio, vLLM). La
pagina la chiede dopo il caricamento, con un limite di risposte al minuto.
Accesa, invia la domanda e i testi dei primi risultati al fornitore scelto.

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
