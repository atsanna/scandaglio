# Scandaglio

Motore di ricerca generalista, multilingue e **rispettoso della privacy**,
scritto in Rust: crawler, import da Common Crawl, indice, ranking, ricerca
semantica, panoramica AI e interfaccia web in un solo eseguibile, con un
servizio di amministrazione separato. **Non traccia nulla**: niente cookie di
tracciamento, niente statistiche di terzi, niente profili, nessuna ricerca nei
registri, nessuna risorsa esterna.

*Read in English: [README.md](README.md).*

Software libero sotto licenza [GNU AGPL-3.0-or-later](LICENSE): vedi
[Licenza](#licenza) più sotto.

[![CI](https://github.com/atsanna/scandaglio/actions/workflows/ci.yml/badge.svg)](https://github.com/atsanna/scandaglio/actions/workflows/ci.yml)
Versione 1.0.1 · [rilasci](https://github.com/atsanna/scandaglio/releases)

**Provalo:** <https://scandaglio.org>. La versione di prova gira su una
macchina con poche risorse, quindi le risposte (la panoramica AI soprattutto)
possono essere lente.

| Pagina iniziale | Ricerca con panoramica AI |
|---|---|
| [![Pagina iniziale](docs/screenshots/home.png)](docs/screenshots/home.png) | [![Risultati con la panoramica AI](docs/screenshots/search.png)](docs/screenshots/search.png) |
| **Mappe** | **Mappe in 3D: terreno, edifici e punti di interesse** |
| [![Mappa del centro di Roma](docs/screenshots/maps.jpg)](docs/screenshots/maps.jpg) | [![Vista 3D del Colosseo con terreno, edifici e punti di interesse](docs/screenshots/maps-3d.jpg)](docs/screenshots/maps-3d.jpg) |

**Mappe in 3D sulle immagini aeree** (ortofoto AGEA, 20 cm):

[![Vista 3D del centro di Roma sulle immagini aeree, con terreno, edifici e punti di interesse](docs/screenshots/maps-3d-satellite.jpg)](docs/screenshots/maps-3d-satellite.jpg)

## Privacy: nessun tracciamento

- **Niente tracciamento.** Nessun cookie di tracciamento, nessuna statistica di
  terzi, nessuna pubblicità, nessun profilo. L'unico cookie contiene le
  preferenze scelte (lingua, tema, SafeSearch…) e resta nel tuo browser.
- **Le ricerche non vengono conservate.** Non finiscono nei registri del
  server: restano pochi minuti in memoria, nella cache delle ricerche ripetute,
  e poi spariscono. Il limite di ricerche al minuto tiene gli indirizzi IP solo
  in memoria, per un minuto.
- **Il browser parla solo con questo server.** Pagine, caratteri, icone,
  script, mappe e tile arrivano da qui, e la Content-Security-Policy vieta di
  caricare qualunque cosa da altri domini. Le miniature delle immagini e il
  meteo li scarica il server, così i siti di origine non vedono né il tuo
  indirizzo IP né la tua ricerca. I link dei risultati non portano il referrer.
- **AI anche in locale.** Con un modello locale (Ollama, incluso nella
  configurazione Docker) la panoramica AI non manda nulla fuori dal server; con
  un servizio esterno gli arrivano solo la domanda e gli estratti delle pagine,
  mai il tuo indirizzo IP o i cookie.
- **In proprio.** Un solo programma sul tuo server: nessun servizio cloud di
  terzi, nessun dato venduto o condiviso. La pagina «Come cercare» di ogni
  installazione spiega tutto questo a chi la usa.

## Uso

Gli eseguibili pronti per Linux x86_64 sono allegati a ogni
[rilascio](https://github.com/atsanna/scandaglio/releases); per compilare dai
sorgenti servono Rust (stable, edizione 2024) e un compilatore C:

```bash
git clone https://github.com/atsanna/scandaglio.git && cd scandaglio
./dist.sh                    # compila e prepara dist/: eseguibile, scandaglio.toml, seeds.txt
cd dist
./scandaglio serve           # ricerca pubblica: http://127.0.0.1:8077
./scandaglio admin           # amministrazione (solo locale): http://127.0.0.1:8078
```

`dist/` è autosufficiente: eseguibile, configurazione e dati viaggiano insieme.
`./dist.sh` si rilancia dopo ogni modifica al codice e aggiorna solo
l'eseguibile. Tutti i lavori si avviano anche dall'amministrazione
(Crawl e indice); da riga di comando (i nomi italiani delle versioni
precedenti, come `aggiorna` o `vettori`, funzionano ancora come alias; lo
stesso vale per i vecchi indirizzi italiani delle pagine, come `/impostazioni`,
che rimandano a quelli inglesi):

| Comando | Cosa fa |
|---|---|
| `crawl` | scandaglia il web da `seeds.txt` e dai siti segnalati; Ctrl-C lo ferma, al lancio successivo riprende |
| `import all` | importa pagine da Common Crawl (file WET): fino a `import.max_files` file della raccolta, saltando quelli già importati. Anche `import latest`, un percorso o un indirizzo |
| `index` | ricostruisce l'indice dall'archivio, a blocchi (memoria costante) |
| `index --new` | aggiorna l'indice senza ricostruirlo: aggiunge le pagine nuove o riscaricate, toglie quelle uscite dall'archivio (secondi invece di minuti; PageRank e duplicati restano quelli dell'ultima ricostruzione) |
| `vectors` | calcola i vettori semantici delle pagine nuove o cambiate, a bassa priorità; alla fine rifà siti simili e punteggi di qualità |
| `images` | con `images.enabled`: scarica le immagini nuove delle pagine indicizzate e ne calcola i vettori, a bassa priorità, per cercarle per contenuto (vedi «Immagini cercate per contenuto») |
| `quality` | rifà i punteggi di qualità dei testi dai vettori semantici (pochi secondi); `quality --train esempi.jsonl` addestra una testa nuova (vedi «Qualità dei testi») |
| `refresh` | ricontrolla le pagine vecchie, legge i feed, fa pulizia di pagine e siti spariti |
| `model` | scarica il modello semantico multilingual-e5-small (circa 470 MB), con `rerank.enabled` il reranker (altri 470 MB) e il modello della lingua fastText lid.176 (circa 1 MB, se `crawl.lang_model` non è `whatlang`), con `images.enabled` il modello immagini–testo SigLIP 2 (circa 1,5 GB); `model semantic`, `model reranker`, `model language` o `model images` per uno solo |
| `lists` | scarica le liste esterne in `data/liste/`: UT1 dei siti per adulti per SafeSearch ed EasyPrivacy dei tracker di terze parti; `lists safesearch` o `lists tracker` per una sola |
| `langs` | copia i cataloghi delle traduzioni in `lang/` per correggerli o aggiungere lingue |
| `maps` | scarica i pacchetti di mappe scelti in `data/mappe/` (tile OpenStreetMap, luoghi GeoNames, MapLibre e font) e toglie quelli non più scelti; `--redownload` riscarica anche i presenti; `maps tiles`, `maps places`, `maps files` per una parte sola |
| `mcp` | server MCP su stdin/stdout per Claude e altri assistenti (vedi sotto) |
| `compact` | comprime l'archivio, sfoltisce la coda degli indirizzi (per sito e in totale, `crawl.max_frontier`), VACUUM |
| `search …` | ricerca dalla riga di comando, con semantica e reranker come il server |
| `evaluate` | misura l'ordinamento sull'insieme di prova (`data/valutazione.toml`) e confronta più configurazioni; `--check` controlla solo che i risultati attesi siano nell'indice (vedi «Valutazione dell'ordinamento») |
| `init` | crea configurazione e semi accanto all'eseguibile se mancano |

Il server pubblico carica da solo, entro 5 secondi e senza riavvio, un indice
ricostruito, i vettori aggiornati, i pesi dei siti e la configurazione cambiata.

**Il testo delle pagine sta solo nell'archivio.** L'indice cerca nel testo e nei
titoli interni delle pagine ma non li conserva: conserva solo i campi brevi
(indirizzo, titolo, descrizione, lingua, date, dati strutturati, immagini).
Quando il testo serve lo legge da `crawl.db` (colonna `body_z`, compressa con
zstd), solo per le pagine che lo usano e con una query sola: estratti dei
risultati mostrati, «Le persone hanno chiesto anche» e risposta in evidenza dai
primi risultati, brani del reranker, scheda di Wikipedia, pagine simili, copia
cache, fonti della panoramica AI, `get_page` dell'MCP e calcolo dei vettori.
La lettura aggiunge meno di un decimo di millisecondo a pagina; la ricerca è
anzi più veloce, perché i documenti conservati sono sei volte più piccoli. Una
pagina riscaricata dopo l'indice mostra nella copia cache il testo nuovo; una
pagina uscita dall'archivio ma non ancora dall'indice mostra la descrizione. Un
indice costruito prima di questa modifica conserva ancora il testo e funziona
come sempre (anche `index --new` lo aggiorna con lo schema che ha): per
liberare lo spazio, circa 2,2 KB a pagina (2 GB su un milione di pagine), serve
una ricostruzione completa con `scandaglio index`.

## Un milione di pagine

L'indice di riferimento ha circa un milione di pagine: la maggior parte da
Common Crawl (circa 18.000 pagine per file WET da 60 MB, cancellato dopo
l'import), il resto dal crawler, che porta freschezza, link per il PageRank e i
siti segnalati. Misure su questo computer (i9-9880H, 61 GB di RAM):

| | |
|---|---|
| spazio | circa 12 KB a pagina: archivio 3,9 GB e indice 5,8 GB a 876.000 pagine; con il testo solo nell'archivio l'indice scende di circa 2,2 KB a pagina (6,2 → circa 4,2 GB a 938.000 pagine) |
| import | circa 8 s per file WET |
| indicizzazione | 7,5 minuti per 876.000 pagine, circa 550 MB di memoria |
| vettori semantici | 13–20 al secondo: circa 14 ore la prima volta, poi solo le pagine nuove |
| ricerca | 0,25–0,5 s (0,6 ms se già in cache) |
| qualità dei testi | 938.000 punteggi in 1–3 s e 40 MB di memoria, dai vettori già calcolati |
| reranker sul processore | 30 risultati in circa 0,8–1 s con brani da 64 token, 1,6–2 s con 128 (misurato col processore già carico) |
| vettori delle immagini | sul processore 0,25–0,5 s per immagine, sulla scheda grafica (Quadro RTX 3000) circa 20 ms; 1,5 KB per immagine su disco e in memoria (vedi «Immagini cercate per contenuto») |
| memoria del crawl | circa 2,6 GB con 1 milione di pagine salvate, 2 milioni di indirizzi in coda e 320.000 siti noti (misurato su un cluster k3s); cresce con gli indirizzi e i siti noti, non con le pagine salvate |
| memoria della ricerca | circa 2,2 GB a riposo per ogni processo `serve` a un milione di pagine (indice, modello semantico e vettori: 368 MB di vettori per milione di pagine) |

**Tante pagine, poca memoria.** Su una macchina con poca memoria (o in un
container con un limite di memoria) imposta `admin.one_job_at_a_time = true`: il
crawl (circa 2,6 GB alle dimensioni qui sopra) e il calcolo dei vettori (modello
semantico e indice, 1,5–2 GB) non girano mai insieme. Con
`crawl.max_pages_per_run` (per esempio 200000) ogni crawl si ferma dopo quel
numero di pagine nuove e si aggiornano indice e vettori: con il crawl
pianificato ogni giorno l'indice cresce ogni notte, invece che solo al
raggiungimento di `crawl.max_pages`.

**Ripartire con tanti siti noti.** Il crawler conserva nell'archivio il
robots.txt di ogni sito per `crawl.robots_cache_hours` (24) e rilegge le sitemap
solo ogni `crawl.sitemap_every_days` (7): un crawl che riparte comincia subito a
scaricare pagine. I siti ancora da conoscere usano al massimo metà di
`crawl.concurrency`, e un sito che non risponde viene riprovato dopo 10, poi 20
minuti (`crawl.unreachable_retries`) prima di mettere da parte le sue pagine
fino al crawl successivo.

## Configurazione

Tutte le opzioni stanno in `scandaglio.toml`, commentate, e si modificano
anche dalla pagina **Configurazione** dell'amministrazione, che riscrive il
file conservando commenti e formattazione e controlla i valori prima di
salvare. I valori predefiniti sono quelli del file di esempio incluso
nell'eseguibile: un'opzione tolta dal file torna al predefinito. Il file si
cerca accanto all'eseguibile, poi nella cartella corrente (`--config` ne indica
un altro); i percorsi relativi valgono rispetto alla sua cartella.

| Sezione | Contenuto | Quando vale |
|---|---|---|
| (in cima) | cartella dei dati | al riavvio |
| `[crawl]` | pagine totali e per sito, parallelismo, pause, profondità, quota per lingua, lingue favorite, siti segnalati, User-Agent, limiti di dimensione, coda per sito, pagine recenti, rinnovo dei siti pieni, feed dei siti segnalati, conteggio dei tracker e loro lista, riconoscimento della lingua (fastText o whatlang) e sua soglia | dal prossimo crawl |
| `[refresh]` | età delle pagine da ricontrollare, soglie di pulizia, feed | dal prossimo aggiornamento |
| `[index]` | memoria, thread, pagine per blocco, PageRank, quasi-duplicati | dalla prossima indicizzazione |
| `[search]` | risultati per pagina e per sito, pesi dei campi, PageRank, notizie e pagine recenti, doppioni tradotti, penalità dei tracker, peso della qualità dei testi | subito |
| `[semantic]` | accesa/spenta, lotti, priorità, soglie della ricerca semantica | subito / dal prossimo calcolo |
| `[quality]` | classificatore di qualità dei testi: acceso/spento, testa da usare, pagine minime per la mediana di una lingua | dal prossimo calcolo dei punteggi; le mediane per lingua subito |
| `[rerank]` | reranker: acceso/spento, modello, risultati riletti, token del brano, lotto, peso, tempo massimo, riordini in parallelo | subito; il modello nuovo al riavvio |
| `[images]` | immagini cercate per contenuto: accese/spente, modello, immagini per esecuzione, limiti di dimensione, siti in parallelo e pausa, lotto, nuovi tentativi, soglia di somiglianza, candidati, peso nella fusione | subito per la ricerca; dal prossimo calcolo per i vettori |
| `[eval]` | valutazione dell'ordinamento: configurazioni da confrontare, esecuzioni conservate | dalla prossima valutazione |
| `[profiles]` | profili di ordinamento: accesi/spenti, profilo predefinito, opzioni che i profili non possono cambiare | subito |
| `[import]` | raccolta Common Crawl, numero di file, quota per lingua | dal prossimo import |
| `[ai]` | panoramica AI: fornitore, modello, chiave, limiti | subito |
| `[server]` | indirizzo, HTTPS, cache, limite per IP, compressione, immagini | subito; indirizzo e HTTPS al riavvio |
| `[gpu]` | scheda grafica per i vettori: auto/gpu/cpu, numero della scheda, memoria minima | dal prossimo calcolo dei vettori |
| `[mcp]` | strumenti di configurazione nel server MCP, caratteri per pagina | al prossimo avvio del server MCP |
| `[ui]` | lingua predefinita delle interfacce, uso della lingua del browser, effetto della home (`home_effect`: carta nautica, onda, particelle, ricerche, nessuno; chi cerca può sceglierne un altro, e il tema chiaro o scuro, dal pulsante «Aspetto» della home o nelle impostazioni) | subito |
| `[admin]` | indirizzo dell'amministrazione | al riavvio |

**Chiave dell'AI.** Nel campo `ai.api_key` (mascherato nel pannello; il file
viene salvato leggibile solo dal proprietario), oppure in una variabile
d'ambiente indicata da `ai.api_key_env`, oppure in un file `.env` accanto a
`scandaglio.toml` con la riga `ANTHROPIC_API_KEY=…`. Per un modello locale:
`provider = "openai"`, `base_url = "http://localhost:11434/v1"` (Ollama),
`model = "…"`, chiave vuota.

**Scheda grafica.** Il calcolo dei vettori semantici (e di quelli delle immagini) può usare una scheda
NVIDIA (sezione `[gpu]`: `mode` = auto, gpu o cpu; `device` = numero della
scheda). Il supporto CUDA sta nella variante `scandaglio-cuda`, che `dist.sh`
compila accanto a `scandaglio` solo se è installato il CUDA Toolkit (`nvcc`),
perché si lega alle librerie CUDA e non partirebbe dove mancano. La pagina
Configurazione mostra le schede riconosciute (con `nvidia-smi`), la memoria
libera, se la variante c'è e dove gireranno i vettori; se scheda, variante o
memoria mancano si usa il processore, e il lotto si adatta alla memoria libera.
Installazione del toolkit su Ubuntu: `sudo apt install nvidia-cuda-toolkit`.

**HTTPS.** `server.tls_cert` e `server.tls_key` con i percorsi dei file PEM;
vuoti, il server parla HTTP (per esempio dietro nginx o Caddy, con
`server.trust_proxy = true` per il limite per IP).

## Amministrazione

Servizio a parte che non va esposto: ascolta solo su indirizzi locali (salvo
`admin.allow_remote = true`); da un altro computer meglio un tunnel SSH o una
VPN. Comunica col server pubblico solo attraverso i file della cartella dati.

**Password.** Si imposta (o si cambia) sul server con `scandaglio password`, che
la chiede due volte senza mostrarla (o la legge da una riga di stdin, per gli
script; almeno 10 caratteri) e salva solo la sua impronta Argon2id nel file
`admin-password` della cartella dei dati, leggibile dal solo proprietario;
`scandaglio password --remove` la toglie. Con Docker:
`docker compose exec admin /opt/scandaglio/entrypoint.sh password`. Con la password, ogni pagina
chiede l'accesso: la sessione vale `admin.session_hours` ore (12 di serie) in un
cookie `HttpOnly` e `SameSite=Strict` (`Secure` in HTTPS), «Esci» la chiude,
cambiare la password chiude tutte le sessioni; dal terzo tentativo sbagliato ci
sono attese crescenti (fino a 15 minuti). Senza password l'amministrazione resta
aperta come prima solo su un indirizzo locale (la Panoramica lo ricorda); con
`admin.allow_remote = true` mostra soltanto la pagina che spiega come impostarla.
I conteggi dell'archivio (milioni di righe) si rifanno in background ogni 2
minuti: Panoramica e Siti mostrano l'ultima fotografia e l'ora in cui è stata fatta.

| Pagina | Cosa fa |
|---|---|
| Panoramica | pagine, siti, lingue, ultima indicizzazione, archivio del crawler, esecuzioni, tracker di terze parti (pagine contate, con e senza tracker, i più diffusi), qualità dei testi (pagine col punteggio, mediana, pagine per fascia); spazio su disco: la cartella dei dati divisa per parti (indice, mappe, archivio, modelli, vettori…), le cartelle di `admin.disk_dirs` (predefinita `ollama`) e lo spazio libero, aggiornati ogni 2 minuti |
| Siti | pagine archiviate e indicizzate, PageRank medio, peso di ogni sito; «Riscarica il sito» toglie le sue pagine e lo riscarica da capo (le più recenti per prime), poi l'indice si aggiorna da solo |
| Pesi dei siti | promuove (> 1), retrocede (< 1) o esclude (0) un sito e i sottodomini, con anteprima |
| Segnalazioni | approva, rifiuta o aggiunge siti da indicizzare; mostra perché un sito non è ancora indicizzato |
| Pulizia | pagine e siti in osservazione, rimozioni |
| Scorciatoie | scorciatoie `!bang`: chiave, nome e indirizzo di ricerca (`{q}` la ricerca, `{lang}` la lingua) |
| Profili | profili di ordinamento: elenco con le regole in breve, aggiunta, modifica ed eliminazione, anteprima di una ricerca senza e con il profilo (primi 10 affiancati), valutazione del profilo sull'insieme di prova |
| Crawl e indice | lavori su due corsie: principale (crawl, import, indice, liste, uno alla volta) e in background (vettori, vettori delle immagini, punteggi di qualità, mappe, valutazione); registri in `data/logs/`. I lavori sono processi a sé (gruppo proprio): Ctrl-C sull'amministrazione non li interrompe |
| Valutazione | insieme di prova per l'ordinamento: medie delle ultime esecuzioni, confronto ricerca per ricerca fra due esecuzioni o configurazioni (menu A e B, differenze in verde e in rosso), aggiunta, modifica ed eliminazione delle ricerche e dei risultati attesi, avvio di una nuova esecuzione |
| Configurazione | tutte le opzioni |

**Pianificazione.** In Crawl e indice il riquadro Pianificazione mostra per ogni
lavoro (crawl con indice aggiornato, aggiornamento, vettori, vettori delle
immagini, punteggi di qualità, pacchetti di mappe, liste SafeSearch e tracker) quando è pianificato, il prossimo e l'ultimo avvio. Orari e
giorni si scelgono direttamente in quel riquadro (menu dell'ora, caselle dei
giorni, «Salva la pianificazione»; nessun giorno = tutti i giorni) o in
Configurazione → Pianificazione (`[schedule]`, con il fuso orario): li esegue l'amministrazione, che quindi deve restare accesa. Un lavoro
la cui corsia è occupata (o mentre un crawl avviato a mano tiene l'archivio) parte
appena si libera; se l'amministrazione era spenta all'ora giusta, parte appena si
riaccende nello stesso giorno. L'ultimo giorno di avvio di ogni lavoro sta in
`data/pianificazione.json`. Nessun cron di sistema da configurare.

Dietro un proxy che la serve sotto il sito pubblico (per esempio Traefik su
`/admin`, vedi «Avvio con Docker») si imposta `admin.base_path = "/admin"`:
l'amministrazione aggiunge il prefisso ai suoi link e ai rinvii.
`admin.public_url` è l'indirizzo del sito pubblico per i link alle copie cache.

**Quando vengono prese in carico le segnalazioni.** Approvare una segnalazione
(o aggiungerne una) avvia da sé un crawl, che poi aggiorna l'indice con le sole
pagine nuove (`index --new`) e calcola i loro vettori: in pochi minuti il sito
è cercabile. Se un crawl è già in corso, la prende entro un minuto (il crawler
controlla ogni minuto) e la mette in testa alla coda; se gira un altro lavoro,
il crawl parte appena quello finisce. Si spegne con
`admin.auto_crawl_suggestions = false`. La
pagina segnalata si scarica (o si riscarica), il sito si visita per primo fino a
`max_per_host` pagine, anche oltre `max_pages`. Alla prima visita del sito il
crawler cerca anche i suoi feed RSS e Atom (`crawl.suggested_feeds`, vedi «Come
funziona»): le voci dei feed passano in coda subito dopo la pagina segnalata, così
gli articoli più recenti arrivano per primi anche senza sitemap. Se il sito ha già
`max_per_host` pagine, le voci più recenti possono prendere il posto delle sue
pagine più vecchie (rinnovo dei siti pieni). Diventa «indicizzata» quando
la pagina è archiviata; compare nei risultati dopo la successiva indicizzazione.
Raggiunto `max_pages`, un crawl visita solo i siti segnalati e si ferma quando
non ne restano: le segnalazioni approvate dopo aspettano il prossimo crawl
avviato (dall'amministrazione o con `scandaglio crawl`), e ogni sito segnalato
può aggiungere fino a `max_per_host` pagine oltre il limite.
Se non viene archiviata, sotto la segnalazione compare il motivo: la pagina
chiede `noindex`, il sito non risponde, risposta HTTP diversa da 200, errore
DNS o di rete, robots.txt, testo troppo breve, limite raggiunto.

## Backup e ripristino

`scandaglio backup` salva in un solo file (`backup/scandaglio-AAAAMMGG-HHMMSS.tar.zst`,
accanto alla configurazione; `backup.dir`) ciò che non si ricostruisce:

- l'archivio del crawler (`crawl.db`) e le impostazioni dell'amministrazione
  (`settings.db`), copiati con `VACUUM INTO` di SQLite: copie coerenti e
  compattate anche mentre il crawler scrive;
- la configurazione (`scandaglio.toml`, `scandaglio.docker.toml`, `seeds.txt`) e
  i file di stato (`valutazione.toml` e le esecuzioni della valutazione,
  `profili.toml`, `pianificazione.json`, voti alla panoramica AI, stato di Kiwix,
  file WET importati);
- con `--full` (o `backup.full = true`) anche indice, vettori, qualità e
  siti simili, per ripartire senza ricalcoli.

Mappe, modelli e file di Kiwix non entrano: si riscaricano. Un manifesto dentro
l'archivio ha dimensione e impronta SHA-256 di ogni file; si tengono gli ultimi
`backup.keep` backup (7). Si pianifica come gli altri lavori (`schedule.backup_at`,
`schedule.backup_days`).

`scandaglio restore <file>` estrae il backup in una cartella di lavoro e lo
**verifica** (impronte di tutti i file, `PRAGMA quick_check` dei database) senza
toccare nulla; con `--yes` poi rimette i file al loro posto. Quelli che c'erano
non si cancellano: vanno in `prima-del-ripristino-<data>/` accanto ai dati. Il
ripristino prende il lucchetto dei lavori che scrivono (non parte se ne gira
uno); se il backup non conteneva l'indice va ricostruito (`scandaglio index`,
poi `scandaglio vectors`); alla fine si riavviano server e amministrazione
(`docker compose restart`) perché leggano i file ripristinati.

Nell'amministrazione, **Crawl e indice → Backup**: elenco dei backup con data,
dimensione e tipo, «Fai un backup adesso» (anche completo), e per ognuno
«Verifica» e «Ripristina» (con conferma; dopo il ripristino parte da sola la
ricostruzione dell'indice se serve).

## Contenuti di Kiwix (Wikipedia offline)

Wikipedia e gli altri progetti Wikimedia (Wikivoyage, Wikizionario, Wikiquote,
Wikisource, Wikibooks, Wikiversità, Vikidia), i siti di Stack Exchange (Stack
Overflow, Math, TeX, Super User, Ask Ubuntu…), la documentazione di DevDocs e i
siti archiviati con zimit si possono importare dai file ZIM di
[Kiwix](https://kiwix.org), invece di scaricarli pagina per pagina: il crawler si
ferma a 200 pagine per sito e Wikimedia chiede di non fare crawling massivo. Nell'amministrazione, **Crawl e indice → Contenuti di
Kiwix**: «Leggi il catalogo» legge il catalogo OPDS di Kiwix (poi si rilegge da
solo una volta al giorno, in `data/kiwix/catalogo.json`); due menu filtrano per
lingua e progetto e nell'elenco si scelgono i pacchetti, con versione
(«senza immagini», «solo introduzioni», «con immagini»), dimensione, voci e data.
«Salva e importa» scrive `kiwix.packages` e avvia `scandaglio kiwix`, poi
l'aggiornamento dell'indice e i vettori:

- scarica i pacchetti nuovi o con una versione più recente da un mirror vicino,
  con ripresa, e verifica l'impronta SHA-256 pubblicata nel metalink;
- importa le voci (non i rinvii) con il loro indirizzo vero
  (`https://it.wikipedia.org/wiki/Roma`), il testo letto dallo stesso parser
  delle pagine scaricate e, al posto della descrizione che Wikimedia non ha,
  l'inizio del testo; le immagini della voce (testo alternativo e didascalia)
  entrano nella scheda Immagini con un indirizzo locale `/offline/<pacchetto>/…`:
  le miniature si leggono dal file ZIM, senza scaricare niente; le voci sparite
  nella versione nuova escono;
- toglie le pagine dei pacchetti non più scelti.

Le pagine dei pacchetti hanno l'origine `kiwix:<pacchetto>` (`urls.origin`):
stanno nell'archivio e nell'indice ma **non contano** nel limite di pagine, nella
quota per lingua né nel limite per sito, e «aggiorna» non le ricontrolla sui
siti (si aggiornano col pacchetto nuovo). Una voce già trovata dal crawler
diventa del pacchetto, senza doppioni. Lo stato dei pacchetti importati è in
`data/kiwix/stato.json`.

**Leggi offline**: con `kiwix.keep_files = true` (di serie) i file ZIM restano in
`data/kiwix/` e nei risultati le voci dei pacchetti hanno il link «Leggi offline»,
che apre la voce letta dal file all'indirizzo `/offline/<pacchetto>/<voce>`, con
il suo stile e i link interni: la pagina arriva da questo server, il sito originale
non riceve richieste, e la voce si legge anche se il server non è collegato a
internet (rete locale, installazione isolata).

Indirizzi per tipo di file (metadato «Scraper»): mwoffliner (Wikimedia)
`https://<Source>/wiki/<voce>`; sotoki (Stack Exchange) `https://<sito>/<percorso>`
con il sito dal nome del pacchetto, solo le domande (non le pagine di utenti e
tag); devdocs2zim `https://devdocs.io/<documentazione>/<pagina>`; warc2zim/zimit
`https://<percorso>` (il percorso comincia col dominio). Il tipo nel catalogo si
riconosce dalla cartella di scaricamento (`/zim/stack_exchange/`, `/zim/devdocs/`,
`/zim/zimit/`…). Gutenberg, iFixit, video (TED, Khan Academy) e mappe non si
importano.

Dimensioni (catalogo di dicembre 2026): Wikipedia italiana senza immagini 10,8 GB
(circa un'ora di import a 460 voci al secondo), solo introduzioni 3,5 GB;
Wikivoyage italiano 0,1 GB; Wikipedia inglese senza immagini 52,7 GB; Stack
Overflow 115 GB, Math Stack Exchange 7,4 GB, Ask Ubuntu 2,8 GB. Lettura
dei file con il crate `zim` (Rust puro, zstd e xz).

### Modalità offline

Dalla scheda Kiwix in Crawl e indice (o con `kiwix.offline_mode = true`) Scandaglio
diventa una biblioteca dei pacchetti scaricati: si cerca solo nelle loro pagine,
i risultati, le fonti della panoramica AI e le immagini aprono la copia offline
(`/offline/<pacchetto>/…`) invece del sito originale, e le cifre della home e
delle statistiche contano solo quelle pagine. Utile in una rete senza internet,
in una scuola o in una biblioteca di consultazione. Le pagine dei pacchetti sono
contrassegnate nell'indice: alla prima accensione, se l'indice è di una versione
precedente, si ricostruisce da solo (qualche minuto). Spegnendola si torna alla
ricerca in tutto l'indice, con il link «Leggi offline» accanto alle voci dei pacchetti.

## Mappe

La scheda **Mappe** (`/maps`) cerca luoghi e li mostra su una mappa vettoriale,
tutta servita dal nostro server: nessuna richiesta a server di mappe esterni.

- **Pacchetti**: uno per paese (31 in catalogo, dall'Italia alla Tunisia), scelti
  nell'amministrazione (Crawl e indice → Pacchetti di mappe, oppure
  `maps.packages`). Le tile sono OpenStreetMap nello schema v4 di Protomaps,
  estratte dall'ultima build del planet (`maps.planet` vuoto) con richieste a
  intervalli, senza scaricare il planet intero: `data/mappe/tiles/<PAESE>.db` fino a
  `maps.max_zoom` (15: strade, edifici, punti di interesse), più
  `tiles/world.db` col mondo fino a `maps.world_max_zoom` (6). L'Italia sono circa
  2,1 milioni di tile, 5,2 GB, scaricati in una decina di minuti.
- **Limiti**: la mappa non esce dal riquadro dei pacchetti scaricati (con un po' di
  margine) e la ricerca dei luoghi mostra solo i loro paesi.
- **Luoghi**: GeoNames, i file dei paesi scelti (con gli staterelli che contengono:
  San Marino e Vaticano con l'Italia), con ricerca a testo completo su nomi, nomi
  senza accenti e nomi alternativi; prima le corrispondenze esatte, il paese della
  lingua dell'interfaccia, le città più abitate.
- **Satellite** (`maps.satellite`, o la casella nella scheda dei pacchetti): il
  mosaico Sentinel-2 2021 di ESA WorldCover (10 m, fino allo zoom 14, CC BY 4.0),
  letto a intervalli dal bucket pubblico `esa-worldcover-s2` e convertito con GDAL
  (`gdal-bin`, già nell'immagine Docker) in `tiles/sat-<PAESE>.mbtiles`, tile WEBP
  trasparenti dove non ci sono dati. Il pulsante **Satellite** della mappa le mostra
  sotto strade ed etichette (vista ibrida). Per l'Italia circa 30 GB letti, alcuni
  GB su disco, più di un'ora; `scandaglio maps satellite` fa solo questa parte.
  Le immagini dei servizi commerciali (Google, Bing, Esri, Mapbox) e le vecchie
  ortofoto del PCN non si possono salvare né ospitare: non si usano.
- **Avviso di mappe più recenti** (`maps.update_check`, `maps.update_days` = 30):
  una volta al giorno l'amministrazione confronta le copie locali con le fonti (la
  build del planet di Protomaps scritta negli archivi, la data degli estratti
  Geofabrik degli indirizzi, i file di GeoNames, l'elenco dei voli AGEA) con poche
  richieste leggere e scrive l'esito in `mappe/aggiornamenti.json`. Se una fonte
  è più recente della nostra copia di almeno `update_days` giorni (build ed
  estratti escono ogni giorno), la Panoramica mostra un avviso con cosa aggiornare
  e il rimando a Crawl e indice → Pacchetti di mappe. WorldCover e il terreno non
  cambiano e non si controllano.
- **Ortofoto AGEA** (foto aeree dei voli 2022–2024, originali a 20 cm): dal 26
  agosto 2026 sono in CC BY 4.0 (note legali del GeoPortale AGEA, «dati di elevato
  valore» del regolamento UE 2023/138). Si preparano con `tools/ortofoto.py` dalla
  copia nazionale di MindEarth su source.coop (Zarr v3 in Web Mercator, livello 0 =
  zoom 18, scaricabile senza credenziali), senza pesare sui server AGEA: lo script
  taglia le tile WebP dello zoom massimo nel riquadro chiesto, salta il mare e
  costruisce gli zoom più bassi rimpicciolendole. Va su una macchina con molti
  processori (pacchetti `zarr>=3 obstore numpy pillow`), poi il file si copia in
  `tiles/orto-<PAESE>.mbtiles`:

      # sulla macchina potente, una regione alla volta nello stesso archivio di lavoro:
      python3 tools/ortofoto.py lavoro.mbtiles 11.44 40.78 14.03 42.84 --delta delta-lazio.mbtiles
      # qui, dopo aver copiato il delta in tiles/:
      python3 tools/ortofoto.py orto-IT.mbtiles --unisci delta-lazio.mbtiles --pota sat-IT.mbtiles

  I blocchi seguono una griglia comune a tutte le regioni, quindi le parti già fatte
  da una regione vicina si saltano; gli zoom bassi si rifanno solo dove cambia
  qualcosa e il delta contiene solo le tile nuove o rifatte.

  Alla fine lo script **verifica gli zoom**: ognuno fra il minimo e il massimo deve
  esserci, con una tile per ogni gruppo di figlie dello zoom sopra; conta anche le
  tile con trasparenze (costa, bordi, lacune) ed esce con errore se qualcosa non
  torna, e allora l'archivio non va installato. Con `--pota` toglie poi dal
  satellite WorldCover le tile coperte per intero da un'ortofoto dello stesso zoom:
  restano il mare aperto, i bordi e le zone non ancora coperte (si recuperano con
  `scandaglio maps satellite`). Il server mostra le ortofoto col pulsante
  Satellite, dallo zoom 0, sopra WorldCover e solo nel riquadro che coprono; da
  lontano il mare aperto prende un solo colore scuro (i fotogrammi lungo la costa
  lascerebbero riquadri più chiari), da vicino si vede il mare vero. Funziona anche
  con le sole ortofoto, senza WorldCover. Campania allo zoom 17: circa 1100
  blocchi, 35 minuti su 32 processori, 4,3 GB. Nitidezza reale 40–60 cm (la copia
  viene dalle tile pubbliche AGEA); anni diversi per regione, quindi cuciture di
  colore; Basilicata più sfocata. AGEA stessa ha qualche striscia senza immagini
  (il suo servizio dà tile vuote per tutti gli anni e gli zoom): lì resta WorldCover.
- **Punti di interesse cercabili**: dallo stesso file OSM degli indirizzi si
  tengono i punti con un nome o una marca e una categoria (amenity, shop, tourism,
  leisure, historic, office, craft, healthcare), con parole di ricerca della
  categoria nelle sei lingue: «distributore esso la caletta» trova il distributore
  Esso (fuel → distributore, benzina, carburante, Tankstelle…). Se le parole non
  bastano, le ultime una o due si provano come località di GeoNames e il resto si
  cerca entro circa 15 km. Il nome esatto di un luogo viene prima dei punti di
  interesse.
- **Nomi nella lingua dell'interfaccia**: con i luoghi si importano anche i nomi
  alternativi di GeoNames per paese (Roma, Rome, Rom…), usati nei risultati e nel
  comune aggiunto a «Cerca sul web».
- **Indirizzi** (`maps.addresses`): con un numero civico nella ricerca («via Roma
  10 Cagliari», «corso Vittorio Emanuele 23/b») la scheda Mappe trova prima gli
  indirizzi, poi i luoghi. Vengono dagli estratti OpenStreetMap per paese di
  Geofabrik (ODbL): il file .pbf si scarica, se ne tengono via, civico, città, CAP e
  coordinate (nodi ed edifici) in `addresses/<PAESE>.db` con ricerca a testo
  completo, poi si cancella (l'Italia: 4,65 milioni di indirizzi, 405 MB). Le parole
  intere contano prima dei prefissi, lo stesso civico compare una volta sola; se la
  ricerca intera non trova niente (un quarto degli indirizzi OSM non ha la città),
  le ultime parole si provano come città di GeoNames e la via si cerca entro circa
  15 km. `scandaglio maps addresses` fa solo questa parte.
- **Vista 3D**: **Edifici 3D** inclina la mappa e alza gli edifici con l'altezza dei
  dati OSM (8 m se manca), con le pareti più scure in basso, la luce quasi dall'alto
  e un'ombra morbida a terra attorno alla base (`maps.shadow_3d`, 35%; 0 la toglie); **Rilievo**, se il terreno è scaricato (`maps.terrain`),
  mette in rilievo montagne e colline con l'ombreggiatura. Accesi insieme, gli edifici
  stanno appoggiati sul terreno. Il terreno viene dalle «Terrain Tiles» di AWS Open Data (EU-DEM
  Copernicus, SRTM e GMTED2010 USGS, ETOPO1 NOAA, attribuzione sulla mappa) fino a
  `maps.terrain_max_zoom` (11, circa 75 m per pixel), in `tiles/dem-<PAESE>.mbtiles`;
  `scandaglio maps terrain` fa solo questa parte.
- **Livelli**: in basso a sinistra, come nelle mappe più note, un riquadro con l'anteprima **Satellite** (diventa **Mappa** quando il satellite è acceso); passandoci sopra col mouse (o al primo tocco) si apre il pannello, che si richiude uscendo, con **Rilievo** (il terreno in 3D, ombreggiato, dai dati di quota), Punti di interesse, Civici, **Edifici 3D** (solo gli edifici in rilievo; con Rilievo acceso si posano sul terreno) ed **Etichette**: col satellite acceso è la vista ibrida; spente le etichette, resta solo l'immagine satellitare. In basso a destra, nello stile delle mappe più note: bussola, posizione e zoom in pulsanti bianchi arrotondati, poi la scala e i crediti in una pillola con «© OpenStreetMap» sempre in vista e le altre fonti (AGEA, ESA, Protomaps, GeoNames, rilievo) dietro il pulsante (i); toccando o spostando la mappa si richiudono. Accendendo Rilievo o Edifici 3D la mappa si inclina (`maps.tilt_3d`, 45°) e quella massima a mano (`maps.max_pitch`, fino a 85°) si scelgono in Configurazione.
- **Civici**: il pulsante **Civici** mostra i numeri civici (dallo zoom 16, in evidenza e sempre visibili).
- **Punti di interesse**: col pulsante **Punti di interesse** (spenti all'apertura), dallo zoom 15 uno spillo per categoria (ristoranti, bar,
  alberghi, musei, chiese, scuole, ospedali, farmacie, negozi, parchi, stazioni,
  parcheggi…) col nome, che compare anche passandoci sopra col mouse; un clic apre un riquadro con il tipo e «Cerca sul web», che cerca nome e comune («Pantheon Roma»). Panchine, alberi, attraversamenti e altro arredo urbano senza nome non si mostrano.
- **MapLibre GL JS** 5.24.1 e i font Noto Sans, scaricati una volta.
- Etichette nella lingua dell'interfaccia (`name:it`, `name:en`…) con ripiego sul
  nome locale. Il browser deve avere WebGL attivo.

Si scarica con `scandaglio maps` o salvando la scelta dei pacchetti
nell'amministrazione: si aggiungono i pacchetti nuovi, si tolgono quelli non più
scelti, si rifanno i luoghi. `scandaglio maps --redownload` (o la casella «Riscarica»)
riprende anche i pacchetti presenti dalla build più recente; ogni archivio nuovo
sostituisce il vecchio solo a fine scaricamento.

**Scheda del luogo nei risultati.** Cercando il nome esatto di una città, un'area,
un lago o un monte dei pacchetti scaricati, a destra dei risultati compare una
piccola mappa col segnaposto, il tipo di luogo, gli abitanti e il meteo (adesso,
minima e massima, vento e i tre giorni successivi); un clic apre la scheda Mappe.
Sui telefoni la scheda sta prima dei risultati. Il meteo (`maps.weather`) viene da
Open-Meteo (CC BY 4.0): lo chiede il nostro server da `/weather` con le sole
coordinate del luogo e lo tiene 30 minuti, il browser non contatta nessuno.
Attribuzioni, mostrate sulla mappa: © OpenStreetMap contributors (ODbL),
Protomaps, GeoNames (CC BY 4.0), © ESA WorldCover project / Contains modified
Copernicus Sentinel data (2021) per le immagini satellitari; MapLibre è sotto licenza BSD-3-Clause.

**Nomi nelle lingue dell'interfaccia.** I punti di interesse si trovano anche
col nome tradotto di OpenStreetMap (`name:en`, `name:de`…: «colosseum» trova il
Colosseo) e si mostrano nella lingua attiva; le vie degli indirizzi prendono i
nomi tradotti scritti nell'indirizzo (`addr:street:de`) o quelli della strada
con lo stesso nome entro circa 1 km (così «Via Roma» di Cagliari non diventa
«Romstraße» per colpa di Bolzano); il comune si mostra coi nomi di GeoNames
(Bolzano → Bozen). Servono gli indirizzi rifatti con questa versione
(`scandaglio maps addresses --redownload`); gli archivi vecchi continuano a
funzionare col solo nome locale.

Lo stesso vale per i **punti di interesse** di OpenStreetMap: con «bar vittoria
nocera inferiore», «farmacia siniscola» o «distributore esso la caletta» la
scheda mostra il punto sulla mappa, la categoria, il comune e quanti altri ce ne
sono; un clic apre la scheda Mappe centrata lì. Per non comparire a sproposito
la scheda di un punto di interesse esce solo se la ricerca ha più parole e le
ritrova tutte (nel punto o nella località), oppure, con una parola sola, se è
esattamente il nome di un punto di una categoria vera (niente armadietti per
pacchi «Amazon» cercando «amazon»). Monumenti e siti di GeoNames col nome
esatto («pantheon», «colosseo») hanno la scheda come le città. La stessa scheda è anche la
prima fonte della **panoramica AI** (nome, categoria, comune, coordinate e i punti
simili vicini, citata come «Mappe · OpenStreetMap» con il link alla mappa):
così a «bar vittoria nocera inferiore» la risposta dice dov'è il bar anche se
nessuna pagina web dell'indice ne parla.

## Avvio con Docker

Serve solo Docker (con Compose v2): l'immagine compila Scandaglio da sé.

```bash
mkdir -p dist                 # configurazione e dati (devono essere tuoi, non di root)
cp .env.example .env          # facoltativo: porte, indirizzo, parti aggiuntive
docker compose up -d          # la prima volta compila l'immagine (qualche minuto)
docker compose exec admin /opt/scandaglio/entrypoint.sh password   # password dell'amministrazione
```

- **Ricerca** su <http://localhost:8077>, **amministrazione** su
  <http://127.0.0.1:8078> (solo da questa macchina; finché la password non c'è
  mostra come impostarla).
- **Configurazione e dati** stanno in `./dist`: al primo avvio si creano
  `scandaglio.toml`, `seeds.txt` e `scandaglio.docker.toml` (la configurazione dei
  container, fatta da `docker/prepara.py`); le modifiche fatte
  dall'amministrazione vanno in quest'ultimo.
- **Primi passi**, dall'amministrazione (Crawl e indice) o da riga di comando:
  `docker compose exec admin /opt/scandaglio/entrypoint.sh model` (modelli
  semantici), poi «Avvia crawl» con «Poi ricostruisci l'indice». Finché non c'è un
  indice la ricerca risponde con zero pagine.
- I container girano con l'utente 1000 (`UID`/`GID` nel `.env` per cambiarlo),
  come i file di `dist/`.

**Parti facoltative**, da aggiungere con `-f` o una volta per tutte con
`COMPOSE_FILE` nel `.env` (file separati da `:`):

| File | Cosa aggiunge |
|---|---|
| `docker-compose.ollama.yml` | Ollama col modello locale per la panoramica AI (`OLLAMA_MODEL`, predefinito `qwen3:4b-instruct`, scaricato al primo avvio), sul processore |
| `docker-compose.gpu.yml` | scheda grafica NVIDIA per i vettori (serve NVIDIA Container Toolkit). I vettori sulla scheda usano `scandaglio-cuda`: compilarlo sul computer con `./dist.sh` (CUDA Toolkit) e usare `SCANDAGLIO_DOCKERFILE=docker/Dockerfile.cuda` con `SCANDAGLIO_BIN=./scandaglio` (gli eseguibili di `dist/`); con l'immagine di serie si usa il processore |
| `docker-compose.ollama-gpu.yml` | scheda grafica anche per Ollama, insieme a `docker-compose.ollama.yml` |
| `docker-compose.traefik.yml` | dietro un Traefik già installato (rete esterna `web`, certificati del file provider): ricerca su `https://$SCANDAGLIO_HOST`, amministrazione su `/admin` solo dalle reti in `SCANDAGLIO_ADMIN_ALLOW`; le porte non si pubblicano più e l'IP di chi cerca arriva da X-Forwarded-For |

Per esempio, tutto insieme:

```bash
COMPOSE_FILE=docker-compose.yml:docker-compose.ollama.yml:docker-compose.gpu.yml:docker-compose.ollama-gpu.yml:docker-compose.traefik.yml
```

Non far girare insieme l'amministrazione del container e quella avviata a mano
sulla stessa cartella dati: fermarne una prima di avviare l'altra.

## Il sito verso l'esterno

Il server pubblico serve anche l'icona della scheda (`/favicon.svg`, il logo;
`/favicon.ico` rimanda lì), `/robots.txt` e `/sitemap.xml`. La sitemap elenca solo
le pagine fisse (home, guida, ricerca avanzata, statistiche, impostazioni, e
mappe e modalità AI se accese) con l'indirizzo con cui il sito è stato raggiunto
(schema dal proxy, `X-Forwarded-Proto`). robots.txt tiene fuori dagli altri
motori i risultati, le API, le miniature, i lavori della mappa e le copie offline
dei pacchetti Kiwix (sono infinite o duplicati delle pagine originali).

## Server MCP

`scandaglio mcp` è un server MCP (Model Context Protocol) su stdin/stdout:
Claude Code, Claude Desktop e gli altri client MCP lo avviano e lo usano come
strumento. In Claude Code:

```bash
claude mcp add scandaglio -- /percorso/di/dist/scandaglio mcp
```

| Strumento | Cosa fa |
|---|---|
| `search` | ricerca con gli operatori della pagina web; titolo, indirizzo, estratto, lingua, data |
| `get_page` | testo di una pagina dell'indice (fino a `mcp.page_chars` caratteri) |
| `index_stats` | pagine, siti, lingue, vettori, ultima costruzione |
| `similar_sites` | siti dal tema più vicino a quello indicato |
| `list_weights`, `set_weight`, `delete_weight` | pesi dei siti |
| `list_suggestions`, `add_suggestion` | segnalazioni (aggiunte già approvate) |
| `get_config`, `set_config` | opzioni di `scandaglio.toml`, controllate come nella pagina Configurazione; le chiavi non si mostrano |
| `start_job`, `job_status` | avvio dei lavori (crawl, aggiornamento, indice, solo pagine nuove, vettori, punteggi di qualità, import) e loro stato |

Gli strumenti di configurazione ci sono solo con `mcp.allow_admin = true`.

## Interfacce multilingua

Ricerca pubblica e amministrazione sono in italiano, inglese, francese,
tedesco, spagnolo e portoghese. La lingua è quella scelta nelle Impostazioni
(o nel selettore in fondo alla barra dell'amministrazione), altrimenti quella
del browser, altrimenti `ui.lang`. I testi stanno in `src/i18n/<lingua>/*.toml`;
`scandaglio langs` li copia in `lang/` accanto alla configurazione, dove si
possono correggere o si aggiunge una lingua nuova (le chiavi mancanti restano in
italiano). Anche la panoramica AI risponde nella lingua dell'interfaccia.

## Panoramica e modalità AI

Con `ai.enabled` la ricerca mostra in cima la **panoramica AI**: il modello
(Claude, o un modello locale compatibile OpenAI come quello di Ollama nel
`docker-compose.yml`) riassume i primi risultati citandoli, e sotto si possono fare
domande successive. La scheda **Modalità AI** (`/ai-mode`, la prima delle schede)
è la stessa cosa a pagina intera, come conversazione: ogni domanda cerca
nell'indice e la risposta cita le pagine; per le domande successive le fonti
devono contenere sia l'argomento della prima domanda sia una parola della nuova
(«qual è il più famoso?» dopo «cosa sono i nuraghi» cerca nuraghi famosi). La
conversazione resta nella scheda del browser finché non si preme «Nuova
conversazione». Vale lo stesso limite di risposte al minuto (`ai.max_per_minute`).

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
| `gatto -site:esempio.it` | esclude un sito |
| `gatto lang:it` | solo una lingua |
| `gatto after:2024-01-01`, `before:2025` | per data di pubblicazione |
| `"il * di roma"` | frase con una parola qualsiasi al posto di `*` |
| `olimpiadi 2020..2024` | uno qualsiasi dei numeri dell'intervallo |
| `define:entropia` | la frase che definisce la parola |
| `relazione filetype:pdf` | solo un tipo di documento |

Nella pagina dei risultati: Strumenti (periodo, lingua, alla lettera, profilo di ordinamento), Affina
(lingue e siti), menu ⋮ (copia cache, pagine simili, stesso sito), ricerche
correlate, «Forse cercavi», completamento, sinonimi, SafeSearch, sitelink,
«Le persone hanno chiesto anche», scheda informativa, risultati arricchiti
schema.org, risposte immediate (calcoli, conversioni, ora nelle città), schede
Immagini, Notizie e Video, **siti simili** (menu ⋮: siti dal tema più vicino, dai vettori semantici medi delle loro pagine) e **scorciatoie `!bang`** (`!w roma` apre la ricerca su Wikipedia, `!gh rust` su GitHub; elenco nella pagina Scorciatoie dell'amministrazione). La stessa pagina tradotta in più lingue compare una
volta sola, nella lingua di chi cerca (`search.collapse_translations`).

**Panoramica AI** (sezione `[ai]`, spenta di default): in cima ai risultati,
in streaming, con elenchi, citazioni come etichette col nome del sito e le
fonti a lato (a risposta finita restano quelle citate). «Mostra di più»,
copia, voto (`data/ai-voti.jsonl`: domanda, voto, ora, modello e fonti citate, niente
indirizzi né cookie) e «Chiedi qualsiasi cosa» per continuare la
conversazione: le domande successive cercano fonti nuove insieme al contesto
della prima, e se sono generiche («dimmi altro») riusano le fonti iniziali.
Claude via API Anthropic, con ripiego automatico, o qualsiasi modello con API
compatibile OpenAI, anche locale. Accesa, invia domanda e testi dei primi
risultati al fornitore scelto.

**Voti alla panoramica AI** (amministrazione, Valutazione): quanti «utile» e
«non utile» in tutto e negli ultimi 30 giorni, per modello, e le ultime risposte
non utili con le fonti citate, per capire se sbagliava la ricerca o il modello.
«Aggiungi alla valutazione» apre una ricerca nuova dell'insieme di prova già
scritta con quella domanda: indicando i risultati attesi, la correzione si misura
con `scandaglio evaluate`. I voti non cambiano le risposte da soli.

**Ricerca semantica.** Con il modello locale multilingual-e5-small ogni pagina
ha un vettore di significato: i risultati si riordinano tenendone conto, e se
nessuna pagina contiene le parole cercate compaiono pagine affini.

**Reranker** (sezione `[rerank]`, spento di default). Dopo la ricerca, un
modello cross-encoder multilingue
([cross-encoder/mmarco-mMiniLMv2-L12-H384-v1](https://huggingface.co/cross-encoder/mmarco-mMiniLMv2-L12-H384-v1),
licenza Apache-2.0, circa 470 MB, `scandaglio model reranker`) legge insieme
la domanda e ciascuno dei primi `top_n` risultati (titolo e inizio del testo,
`passage_tokens` token) e dà a ognuno un giudizio di pertinenza. Il giudizio
(portato fra 0 e 1) si mescola alla posizione che il risultato aveva, col peso
`weight`: le pagine che il modello trova davvero pertinenti salgono, quelle
che giudica estranee scendono, e quando non è sicuro l'ordine resta quasi
quello di prima. Il modello si carica una volta sola, al primo uso (o
all'avvio del server), sulla scheda grafica se `[gpu]` lo permette, altrimenti
sul processore. Il calcolo procede a lotti di `batch` risultati su un thread a
parte, al massimo per `budget_ms` millisecondi: se il tempo finisce si
riordinano solo i lotti già valutati, e se il modello manca, è occupato da
`max_parallel` ricerche o non risponde, i risultati escono nell'ordine di
prima. Sul processore costa circa un secondo per ricerca con i valori
predefiniti (30 risultati, brani da 64 token): per questo è spento; con 20
risultati il tempo scende di un terzo. `RUST_LOG=scandaglio=trace` mostra il
giudizio del modello su ogni risultato. Altri modelli XLM-RoBERTa (per esempio
`BAAI/bge-reranker-base` o `BAAI/bge-reranker-v2-m3`, più grandi e adatti alla
scheda grafica) si scelgono con `rerank.model`, si scaricano con lo stesso
comando e valgono dal riavvio.

**Immagini cercate per contenuto** (sezione `[images]`, spenta di default).
Nella scheda Immagini si trovano di solito le immagini il cui testo
alternativo o la cui didascalia contiene le parole cercate. Con questa
funzione si trovano anche quelle che *mostrano* ciò che si cerca: «tramonto sul
mare» trova le foto di tramonti anche senza alcun testo, e lo stesso per
«sunset over the sea», «coucher de soleil sur la mer» o «Sonnenuntergang am
Meer», perché il modello è multilingue. Un modello immagini–testo trasforma
ogni immagine e ogni ricerca in un vettore dello stesso spazio; immagine e
testo che si somigliano hanno vettori vicini.

- *Modello*: [SigLIP 2](https://huggingface.co/google/siglip2-base-patch16-256)
  di Google (`google/siglip2-base-patch16-256`, licenza Apache-2.0, circa 1,5 GB:
  parte visiva 93 milioni di parametri, parte testuale 282 milioni, vettori da
  768 numeri), eseguito in locale con candle, sul processore o sulla scheda
  grafica (variante `scandaglio-cuda`, come i vettori semantici). Si scarica
  da Hugging Face con `scandaglio model images` in `data/models/` (ripreso se
  interrotto, dimensioni e impronte SHA-256 controllate); i pesi non stanno nel
  repository. Riferimento: M. Tschannen e altri, «SigLIP 2: Multilingual
  Vision-Language Encoders with Improved Semantic Understanding, Localization,
  and Dense Features», 2025. In alternativa `images.model` accetta altri modelli
  della stessa famiglia: `google/siglip2-base-patch16-224` (immagini a 224 pixel,
  circa un quarto più veloce) o `google/siglip-base-patch16-256-multilingual`
  (la prima versione multilingue, Apache-2.0); cambiandolo, i vettori si
  ricalcolano tutti.
- *Calcolo* (`scandaglio images`, dall'amministrazione «Calcola i vettori
  delle immagini nuove» in Crawl e indice, o pianificato con
  `schedule.images_at`): per le immagini delle pagine indicizzate e la loro
  anteprima (`og:image`) scarica quelle che non hanno ancora un vettore, con lo
  User-Agent del crawler, rispettando robots.txt, una alla volta per sito con
  `images.delay_ms` di pausa (`images.concurrency` siti insieme), al massimo
  `images.max_kb` per immagine; salta SVG, icone e immagini più piccole di
  `images.min_side` pixel. Le immagini dei pacchetti Kiwix si leggono dal file
  ZIM, senza rete. Al massimo `images.max_per_run` immagini per esecuzione, prese
  a turno dai siti; le altre la volta dopo. I vettori già calcolati si riusano,
  le immagini che non si leggono si riprovano dopo `images.retry_days` giorni, i
  progressi si salvano ogni 15 minuti e Ctrl-C (o «Ferma») salva ciò che è
  pronto. Gira a bassa priorità.
- *Immagini senza descrizione*: il crawler di solito tiene solo le immagini con
  un testo alternativo o una didascalia. Con `images.enabled` tiene anche le
  altre, nei posti lasciati liberi (`crawl.max_images_per_page`): entrano dalle
  pagine scaricate o ricontrollate dopo l'accensione (`scandaglio refresh`,
  «Riscarica il sito»), poi `scandaglio index` e `scandaglio images`.
- *Ricerca*: la ricerca diventa un vettore con la parte testuale del modello
  (su un altro thread, mentre si cerca per testo; le ultime 512 ricerche restano
  in memoria), si confronta con tutti i vettori delle immagini (in parallelo:
  circa 35 ms con 200.000 immagini; oltre qualche milione servirebbe un indice
  approssimato come HNSW) e si tengono le `images.candidates` più vicine sopra la
  soglia `images.min_logit` (nella scala del modello, così vale anche per gli
  altri modelli SigLIP). Restano solo quelle delle pagine che passano gli stessi
  filtri della ricerca: SafeSearch, lingua, `site:` e `-site:`, date, profilo di
  ordinamento, siti esclusi. Poi le immagini trovate per testo e quelle trovate
  per contenuto si fondono per posizione (reciprocal rank fusion, costante
  `semantic.fusion_k`, peso `images.weight`): le immagini trovate in tutti e due
  i modi salgono in cima. Con «alla lettera» si cerca solo per testo.
- *Spazio e tempi* (misurati su questo computer, i9-9880H col processore già
  carico): circa 1,5 KB per immagine in `data/image_vectors.bin`, la stessa
  quantità in memoria nel server, più circa 1,2 GB per la parte testuale del
  modello. Sul processore 0,25–0,5 s per immagine (0,4 s in media), sulla
  scheda grafica circa 20 ms con lotti da 8–32 immagini (1,2 GB di memoria
  della scheda); il vettore di una ricerca costa 0,1–0,15 s sul processore. Con
  le circa 160.000 immagini distinte dell'indice di riferimento: circa 250 MB
  su disco, 18 ore di calcolo sul processore o meno di 3 sulla scheda grafica,
  ma lo scaricamento educato (una immagine al secondo per sito) può durare di
  più quando un solo sito ha decine di migliaia di immagini.

Per accenderla: `images.enabled = true` (Configurazione dell'amministrazione o
`scandaglio.toml`), `scandaglio model images`, poi `scandaglio images`
(anche più volte, fino a esaurire le immagini). Il server usa i vettori entro 5
secondi da ogni salvataggio, senza riavvio.

**Siti con tracker più in basso.** Il crawler conta in ogni pagina i tracker
di terze parti: script, immagini (i «pixel»), iframe e fogli di stile caricati
da un altro sito, più gli indirizzi scritti negli script in linea e nei blocchi
`noscript` (così si vedono anche il pixel di Facebook e Google Tag Manager
inseriti da codice), confrontati con la lista
[EasyPrivacy](https://easylist.to/) (licenza GPLv3 o CC BY-SA 3.0).
`scandaglio lists` la scarica da `crawl.tracker_list` e ne tiene solo le regole
per dominio (`||dominio^`) o dominio e percorso (`||facebook.com/tr?`), circa
52.000, in `data/liste/tracker.txt`; le regole limitate a certi siti
(`domain=`), le espressioni regolari e i filtri cosmetici si scartano. Una
risorsa conta solo se sta su un altro sito (dominio registrabile diverso:
`cdn.esempio.it` è lo stesso sito di `www.esempio.it`), e si contano i siti
traccianti distinti: due script di `doubleclick.net` valgono uno. L'archivio
salva quanti sono e quali (colonne `trackers` e `tracker_hosts` di `pages`,
aggiunte da sole all'apertura senza riscrivere la tabella; -1 = non si sa),
l'indice li tiene in un campo veloce. La ricerca moltiplica il punteggio per
1 / (1 + `search.tracker_weight` × ln(1 + tracker)): con il peso predefinito
0,15 una pagina con un tracker vale circa il 91%, con tre l'83%, con dieci il
74%; 0 spegne la penalità. Le pagine di cui non si sa restano come sono: quelle
importate da Common Crawl (il file WET ha solo il testo) e quelle archiviate
prima di questa funzione, perché l'archivio conserva il testo estratto e non
l'HTML, quindi non si possono ricontare senza riscaricarle: si contano da sole
quando vengono riscaricate (`refresh` riprende le pagine cambiate, «Riscarica
il sito» e le pagine segnalate le riprendono comunque). Il menu ⋮ di ogni risultato dice quanti
tracker ha la pagina, se si sa. Serve una ricostruzione completa dell'indice
(`scandaglio index`) perché il campo entri nell'indice: con un indice più
vecchio la ricerca funziona come prima e la penalità non ha effetto.

**Qualità dei testi** (sezione `[quality]`). Ogni pagina riceve un punteggio da
0 a 5 sul valore del suo contenuto, come fa il classificatore di
[FineWeb-Edu](https://huggingface.co/HuggingFaceFW/fineweb-edu-classifier) ma
in tutte le lingue: 0 problematico (spam, testo rotto, pornografia, casinò), 1
nessun valore (menu, pagine di accesso, negozi senza testo), 2 minimo, 3 di
base, 4 buono, 5 eccellente. Serve soprattutto per le pagine di Common Crawl,
che non hanno link per il PageRank, e affianca le regole a mano di sempre
(pagine troppo corte, fatte di link, d'errore), che restano.

- *Il modello.* Non c'è un secondo modello da far girare sui testi: il
  punteggio è una regressione lineare (una «testa», 384 pesi e un termine noto,
  inclusa nell'eseguibile in `src/quality/testa.json`) sul vettore
  multilingual-e5-small che la pagina ha già per la ricerca semantica. È la
  stessa ricetta di FineWeb-Edu (modello di vettori fermo, testa addestrata
  sopra). La testa viene dai giudizi umani di
  [FineWeb-C](https://huggingface.co/datasets/data-is-better-together/fineweb-c)
  (volontari che hanno giudicato pagine di Common Crawl, licenza ODC-By 1.0):
  19.803 pagine nelle 32 lingue con almeno lo 0,2% dell'indice; le lingue rare
  restano fuori perché lì «problematico» vuol dire quasi sempre «lingua
  sbagliata». Il classificatore inglese di FineWeb-Edu non si usa: è solo
  inglese (un terzo dell'indice) e chiede un secondo modello sui testi.
- *Quanto ci azzecca.* Su un insieme di prova mai visto (511 pagine giudicate da
  tre persone, [JQL](https://huggingface.co/datasets/JQL-AI/JQL-Human-Edu-Annotations),
  ODC-By, con le traduzioni nelle altre lingue) l'ordine dei punteggi somiglia a
  quello umano con una correlazione di Spearman di 0,63 in inglese (che
  nell'addestramento non c'è), 0,65–0,68 in tedesco, spagnolo, francese,
  italiano, portoghese, olandese e polacco, 0,63 in cinese. Vuol dire: separa
  bene spam, pornografia, pagine vuote o di servizio dagli articoli e dalle
  pagine informative, ma fra due pagine discrete sbaglia spesso. Russo e
  giapponese non sono in JQL: sul decimo di FineWeb-C tenuto fuori (giudizi di
  una persona sola, più rumorosi) stanno a 0,54 e 0,53, come l'italiano (0,51)
  e lo spagnolo (0,47). Il testo letto è lo stesso del vettore (titolo e primi 128
  token): una pagina che comincia con un lungo menu sembra peggiore di quel che è.
- *Lingue diverse.* La testa non dà lo stesso punteggio alla stessa pagina
  scritta in lingue diverse (sulle traduzioni di JQL la media va da 1,5
  dell'ucraino e 1,65 dell'inglese a 2,4 del cinese), e nell'indice la pagina
  tipica vale 1,1 in inglese e spagnolo, 1,5 in italiano, 1,7 in tedesco. Per
  questo nell'ordinamento ogni pagina si confronta con la pagina tipica (la
  mediana) della sua lingua, calcolata dal motore all'apertura per le lingue
  con almeno `quality.per_language_min` pagine (1000); le altre usano la
  mediana di tutto l'indice.
- *Nell'ordinamento.* Il punteggio si moltiplica per ((1 + punteggio) /
  (1 + mediana della lingua)) elevato a `search.quality_weight` (0 = spento):
  con 0,4 una pagina inglese da 0 varrebbe circa il 75%, una da 2,5 il 123%.
  **È spento di proposito**: sull'insieme di prova (6 dicembre 2026) ogni peso
  peggiora l'ordine, sia nelle ricerche di un sito preciso sia in quelle
  informative (nDCG@10: 0,766 spento, 0,740 con 0,2, 0,696 con 0,4, 0,628 con
  0,7; nelle informative da 0,902 a 0,827 con 0,4). Le home page e le pagine
  brevi ma giuste prendono punteggi bassi. Resta disponibile per i profili di
  ordinamento (per esempio `weights = "search.quality_weight=0.3"`). Il
  fattore si applica al punteggio delle parole e di nuovo dopo la fusione con
  la ricerca semantica, che guarda solo le posizioni e altrimenti lo
  cancellerebbe (e lascerebbe passare le pagine di accesso che la semantica
  trova «affini» a tutto). Il peso è dolce di proposito: sposta di qualche
  posizione, non rovescia la pertinenza. Le pagine senza punteggio (senza
  vettore) restano come sono.
- *Calcolo e file.* I punteggi stanno in `data/quality.bin` (id e punteggio in
  un byte, circa 9 byte a pagina), accanto a `vectors.bin`: niente
  ricostruzione dell'indice, e senza il file la ricerca funziona come prima. Si
  rifanno da soli alla fine di ogni `scandaglio vectors` (e a ogni suo
  salvataggio intermedio), oppure con `scandaglio quality` o dal riquadro
  «Qualità dei testi» in Crawl e indice: si rifà tutto ogni volta, perché per
  938.000 pagine bastano un paio di secondi (leggere `vectors.bin` costa più del
  calcolo). La parte costosa sono i vettori, già calcolati a parte solo per le
  pagine nuove o cambiate: 13–20 al secondo sul processore (circa 14 ore la
  prima volta per un milione di pagine), 150–250 al secondo sulla Quadro RTX
  3000 (circa un'ora e un quarto). Il server pubblico ricarica il file entro 5
  secondi.
- *Rifare la testa.* `python3 -I tools/esempi_qualita.py addestramento
  esempi.jsonl` scarica gli esempi (circa 40 minuti, con pause per il limite di
  richieste di Hugging Face), `prova prova.jsonl` l'insieme di JQL; poi
  `scandaglio quality --train esempi.jsonl --test prova.jsonl` calcola i
  vettori degli esempi (sulla scheda grafica se `[gpu]` lo permette; la prima
  volta un paio di minuti sulla scheda, mezz'ora o più sul processore, poi
  restano in `esempi.jsonl.vettori`), sceglie la regolarizzazione su un decimo
  degli esempi tenuto fuori, stampa le misure lingua per lingua e scrive la
  testa in `data/models/qualita.json`; `quality.head = "models/qualita.json"`
  la usa al posto di quella inclusa. Il formato degli esempi è una riga JSON
  per pagina con `text`, `score` (0–5) e `lang`: si può addestrare su giudizi
  propri.

La Panoramica mostra quante pagine hanno il punteggio, la mediana, le pagine per
fascia e la pagina tipica delle lingue principali; `scandaglio search` scrive il
punteggio di ogni risultato e l'API lo restituisce nel campo `quality`.

API: `/api/search?q=…` (parametri `p`, `t`, `lr`, `v`, `pr`), `/suggest?q=…`.

## Profili di ordinamento

Un profilo è un insieme di regole salvate che chi cerca sceglie per la sua
ricerca (idea presa dalle «optics» di Stract, senza codice): dal menu
**Profilo** degli Strumenti dei risultati, con `pr=<chiave>` nell'indirizzo
(`pr=-` = nessuno), o come predefinito nelle Impostazioni (salvato nel cookie
come le altre preferenze). Chi non sceglie usa `profiles.default` (vuoto =
nessun profilo, l'ordinamento di sempre). Un profilo vale solo per quella
ricerca, anche per le pagine successive, le altre schede, la panoramica AI e la
modalità AI, che cercano le fonti con lo stesso profilo; le altre ricerche nello
stesso momento non ne risentono.

Ogni profilo combina:

| Regola | Effetto |
|---|---|
| `sites`, `exclude_sites` | solo questi siti / mai questi siti, sottodomini compresi |
| `langs` | solo pagine in queste lingue |
| `filetypes` | solo questi tipi di file (`html`, `pdf`, `docx`, `odt`…) |
| `kinds`, `exclude_kinds` | tipi di pagina dai dati strutturati schema.org: `video`, `prodotto`, `ricetta`, `evento` (molte pagine non li dichiarano) |
| `max_age_days` | solo pagine pubblicate negli ultimi giorni (contano solo le pagine con una data) |
| `paths`, `exclude_paths` | parole dell'indirizzo, come `/blog/` o `/news/sport/` (più parole: di seguito). Si confrontano con le parole di tutto l'indirizzo, nome del sito compreso: `/blog/` vale anche per `blog.esempio.it`; basta che ce ne sia una |
| `boosts` | pesi di siti o elenchi di siti: `{ sites = ["a.it", "b.it"], weight = 1.5 }` (più di 1 sale, meno di 1 scende; si aggiungono a quelli della pagina Pesi dei siti) |
| `weights` | valori di ordinamento cambiati, nella forma della valutazione: `"search.pagerank_weight=0.2 rerank.enabled=true"` |

I valori di `weights` possono essere tutti i numeri e i sì/no delle sezioni
`[search]`, `[semantic]` e `[rerank]`, anche quelli aggiunti in futuro, tranne
quelli di `profiles.locked` che non riguardano l'ordinamento (risultati per
pagina, lotti, thread…); si controllano come la configurazione (stessi limiti).
Durante la ricerca con un profilo la configurazione con quei valori vale solo
sul thread di quella ricerca. `search.freshness_all_tabs` porta la spinta delle
pagine recenti della scheda Notizie in tutte le schede.

I profili stanno in `data/profili.toml`: un file TOML perché un profilo è fatto
di elenchi, si legge e si corregge bene a mano e si copia da un'installazione
all'altra, come l'insieme di prova della valutazione. Finché il file manca
valgono i profili di esempio inclusi nell'eseguibile (`profili.toml` del
progetto, con il formato spiegato in cima); la pagina **Profili**
dell'amministrazione lo scrive (in modo atomico) e il server pubblico lo
ricarica entro pochi secondi. I profili di esempio, con nome e spiegazione nelle
sei lingue:

| Profilo | Regole |
|---|---|
| Notizie recenti (`notizie`) | solo pagine con una data dell'ultimo anno; spinta delle pagine recenti in tutte le schede (`news_freshness_boost` 2,5, `news_freshness_days` 14) |
| Blog e opinioni (`blog`) | parole dell'indirizzo come `/blog/`, `blogspot`, `wordpress`, `substack`, `medium`, `/opinioni/`, `/editoriale/`; PageRank meno importante (0,15), così emergono anche i blog piccoli |
| Documentazione tecnica (`documentazione`) | parole dell'indirizzo come `/docs/`, `/manual/`, `/reference/`, `/api/`, `/wiki/`, `readthedocs`; MDN, docs.rs, docs.python.org, Microsoft Learn, ArchWiki e altri siti noti ×1,5 |
| Contenuti educativi (`educativi`) | Wikipedia e progetti fratelli, Treccani, Britannica, Khan Academy, OpenStax ×1,6; niente schede di prodotto; PageRank più importante (0,5) |
| Senza commercio (`senza-commercio`) | niente schede di prodotto, una trentina di grandi negozi online (Amazon, eBay, AliExpress, Temu, Zalando, Subito, comparatori di prezzi…) e indirizzi con parole come `/shop/`, `/cart/`, `/carrello/`, `/prodotto/`, `/offerte/`. È un'approssimazione: qualche negozio passa, qualche pagina utile sparisce |

Le parole dell'indirizzo e i tipi di pagina sono euristiche: riconoscono molte
pagine ma non tutte. Con un profilo che filtra, le pagine affini trovate dalla
ricerca semantica senza le parole cercate passano anch'esse dai filtri.

Dalla riga di comando: `scandaglio search --profile notizie elezioni sardegna`
e `scandaglio evaluate --profile blog` (ogni configurazione con quel profilo; il
nome dell'esecuzione lo ricorda). La pagina Profili ha lo stesso pulsante
«Valuta con l'insieme di prova».

## Valutazione dell'ordinamento

Un insieme di prova di circa cento ricerche, ciascuna con i risultati attesi e il
loro voto, misura se una modifica all'ordinamento (pesi, semantica, reranker,
profili) migliora o peggiora i risultati. Si usa prima e dopo ogni
modifica e per decidere se accendere il reranker.

**Le ricerche di prova** stanno in `data/valutazione.toml`; se il file manca si
usa quello incluso nell'eseguibile (`valutazione.toml` del progetto), copiato
nella cartella dei dati alla prima esecuzione. Si modifica a mano o dalla pagina
Valutazione dell'amministrazione, che lo riscrive in modo atomico (file
temporaneo e poi rinomina, come la configurazione). Ogni ricerca ha il testo, la
lingua di chi cerca (usata come lingua dell'interfaccia nella ricerca di prova),
il tipo (`nav`: si cerca un sito preciso; `info`: un'informazione), le note e i
risultati attesi:

```toml
[[query]]
text = "la nuova sardegna"
lang = "it"
kind = "nav"
expected = [
  { url = "https://www.lanuovasardegna.it/", grade = 3 },  # una pagina precisa
  { host = "lanuovasardegna.it", grade = 2 },             # tutto il sito, sottodomini compresi
]                                                         # anche { prefix = "https://…/", grade = 1 }
```

Il voto va da 1 (utile) a 3 (la risposta giusta). Nel confronto degli indirizzi
non contano http o https, «www.», la barra finale, il frammento (`#…`) e i
caratteri scritti come `%C3%A0`. Ogni risultato atteso vale una volta sola: il
primo risultato che lo soddisfa prende il suo voto (due pagine dello stesso sito
atteso non contano due volte). Una ricerca senza risultati attesi dice che
nell'indice non c'è una buona risposta (scritto nelle note): non entra nelle
medie, ma il riassunto mostra che cosa restituisce il motore, per vedere che non
ne inventi. L'insieme di partenza ha 115 ricerche adatte a questo indice
(siti ufficiali, notizie sarde e italiane, documentazione tecnica, pagine in
inglese, francese, tedesco, spagnolo, portoghese, polacco, russo, giapponese e
cinese, qualche parafrasi che non usa le parole del titolo), con 180 risultati
attesi controllati uno per uno sull'indice; 9 non hanno una buona risposta.

**Le misure**, per ogni ricerca e in media, vanno da 0 a 1 (più alto è meglio)
e guardano i primi 10 risultati, come la prima pagina:

| Misura | Che cosa dice |
|---|---|
| nDCG@10 | quanto l'ordine dei primi 10 risultati si avvicina a quello ideale. Ogni risultato atteso vale 2^voto − 1 (1, 3 o 7) diviso per il logaritmo in base 2 della posizione più uno: in cima vale tutto, al secondo posto il 63%, al decimo il 29%. La somma si divide per quella dell'ordine perfetto (i risultati attesi in fila, dal voto più alto) |
| MRR | il reciproco della posizione del primo risultato utile: 1 se è il primo, 0,5 se è il secondo, 0,33 se è il terzo, 0 se non ce n'è nei primi 10 |
| P@5 | la quota dei primi 5 risultati che sono attesi (con una sola risposta giusta il massimo è 0,2) |
| Recall@10 | la quota dei risultati attesi che compaiono fra i primi 10 |

**Il comando** `scandaglio evaluate` passa ogni ricerca al motore come il server
pubblico (pesi dei siti, SafeSearch, semantica e reranker secondo la
configurazione), una volta per ogni configurazione da confrontare, e stampa
medie, nDCG di ogni ricerca con le differenze, le 5 migliori e le 5 peggiori, le
ricerche senza risposta e i risultati attesi che non sono più nell'indice.
L'indice si apre solo in lettura. Le configurazioni sono quelle di
`eval.variants`, oppure quelle date con `--variant` (ripetibile), nella forma
`"nome: sezione.chiave=valore …"`: `base` è la configurazione in uso così com'è,
le altre ne cambiano solo i valori indicati.

```bash
scandaglio evaluate                                       # le configurazioni di eval.variants
scandaglio evaluate --variant base --variant "r05: rerank.enabled=true rerank.weight=0.5"
scandaglio evaluate --only cagliari --no-save       # solo alcune ricerche, senza salvare
scandaglio evaluate --check                            # i risultati attesi sono nell'indice?
scandaglio evaluate --profile notizie                     # con un profilo di ordinamento
```

Ogni esecuzione si salva in `data/valutazione/AAAAMMGG-HHMMSS.json` (data,
pagine nell'indice, per ogni configurazione i valori cambiati, le medie e per
ogni ricerca misure, tempo e primi 10 risultati con il voto preso); se ne
tengono `eval.keep_runs`. Il reranker usa un solo modello per esecuzione:
varianti con `rerank.model` diversi vanno provate in esecuzioni separate.
Conviene dare al reranker un `budget_ms` largo (come nella variante predefinita)
per misurarne la qualità e non i tempi del processore in quel momento.

**La pagina Valutazione** dell'amministrazione mostra le medie delle ultime
esecuzioni, un confronto ricerca per ricerca fra due configurazioni scelte nei
menu A e B (anche della stessa esecuzione: per esempio base e reranker), dalla
più peggiorata alla più migliorata, il modulo per aggiungere, modificare o
togliere ricerche e risultati attesi, e il pulsante per avviare un'esecuzione.
L'esecuzione gira come lavoro nella corsia in background di Crawl e indice: legge
l'indice senza scriverlo, quindi non deve aspettare né fermare crawl, import e
indice della corsia principale, che durano ore; la corsia in background ospita
vettori e mappe ed è libera quasi sempre.

**Prima misura** (6 dicembre 2026, 938.415 pagine, 106 ricerche con risultati
attesi; reranker con i valori predefiniti di `[rerank]` e tempo massimo largo):

| Configurazione | nDCG@10 | MRR | P@5 | Recall@10 | ms a ricerca |
|---|---|---|---|---|---|
| base (semantica accesa, reranker spento) | 0,766 | 0,873 | 0,249 | 0,821 | 190–360 |
| senza semantica | 0,733 | 0,857 | 0,238 | 0,784 | 30–60 |
| reranker, peso 0,7 (predefinito) | 0,758 | 0,872 | 0,242 | 0,818 | 830–3.100 |
| reranker, peso 0,5 | 0,759 | 0,884 | 0,245 | 0,804 | 2.900 |
| reranker, peso 0,3 | 0,765 | 0,883 | 0,247 | 0,809 | 1.900 |
| reranker, brani da 128 token | 0,759 | 0,870 | 0,247 | 0,813 | 2.200 |

I tempi dipendono dal carico del processore in quel momento. La semantica
aiuta soprattutto le informazioni (nDCG 0,902 contro 0,849) e le parafrasi; i
siti precisi restano il punto debole (nDCG 0,641: «der spiegel», «el mundo
periódico», «le monde», «united nations» non trovano la home del sito, che pure
è nell'indice). Il reranker migliora alcune ricerche (unione sarda, raiplay,
bbc news, claude api) ma ne peggiora altrettante, soprattutto di navigazione
(mozilla, sqlite, trenitalia, faz: preferisce pagine interne alla home): con
questi pesi non vale il secondo in più a ricerca e resta spento.

## Come funziona

```
seeds.txt, segnalati ─► crawl ─┐
Common Crawl (WET) ──► importa ─┴► data/crawl.db ─► index ─► data/index ─► serve
                                                    vettori ─► data/vectors.bin ─┤
                                                    qualita ─► data/quality.bin ─┘
```

| Modulo | Compito |
|---|---|
| `crawl/` | ciclo, ripresa e segnalati, scheduler con quote per lingua, robots.txt, richieste con nuovi tentativi, motivi degli scarti (`reasons`), feed, sitemap, aggiornamento |
| `import/` | file WET di Common Crawl: lettura in streaming, scaricamento, quota per lingua |
| `parse/` | testo, date, charset, schema.org, immagini, feed, risorse caricate dalla pagina, PDF/DOCX/ODT |
| `text/` | analizzatori per lingua, simhash, codici e nomi delle lingue, riconoscimento della lingua (`langid`: fastText lid.176 o whatlang) |
| `trackers/` | lista EasyPrivacy ridotta ai domini, confronto delle risorse, conteggio per pagina, fattore di ordinamento |
| `index/` | catalogo leggero, PageRank, quasi-duplicati, scrittura a blocchi |
| `search/` | operatori, ranking, pesi dei siti sui candidati, semantica, reranker, doppioni tradotti, pagina dei risultati |
| `eval/` | valutazione dell'ordinamento: ricerche di prova, confronto degli indirizzi, misure, configurazioni da confrontare, esecuzioni salvate |
| `semantic/` | modelli (vettori e cross-encoder del reranker), scaricamento, calcolo dei vettori a bassa priorità con salvataggi periodici |
| `vision/` | immagini cercate per contenuto: modello SigLIP (parte visiva e testuale), scaricamento con controllo delle impronte, lavoro `images` (scaricamento educato, decodifica, vettori), archivio `image_vectors.bin` in mezza precisione, fusione per posizione |
| `quality/` | classificatore di qualità dei testi: testa lineare sui vettori, punteggi in quality.bin, addestramento, fattore di ordinamento |
| `ai/` | prompt, streaming Anthropic e OpenAI, Markdown sicuro |
| `web/` | server pubblico: pagine, panoramica AI, cache, limite per IP, HTTPS |
| `admin/` | amministrazione: una pagina per file |
| `config/` | sezioni, valori dal file di esempio, modulo della pagina Configurazione |
| `i18n/` | cataloghi delle lingue e scelta della lingua |
| `store.rs`, `settings.rs` | archivio SQLite del crawler; pesi e segnalazioni |
| `pagetext.rs` | testo delle pagine letto dall'archivio in sola lettura, a gruppi, per estratti, copia cache, fonti e vettori |

**Pagine recenti per prime.** Con `crawl.prefer_recent` le sitemap si leggono
dalla più recente (prima quelle delle notizie, poi per `lastmod`) e i loro
indirizzi dal più nuovo; nella coda di un sito le pagine con una data
(nell'indirizzo, `/2024/05/31/`, o dalla sitemap e dai feed) passano davanti
alle più vecchie.
`crawl.max_age_days` scarta le pagine più vecchie di N giorni (0 = nessun limite).

**Rinnovo dei siti pieni.** Un sito che ha già `max_per_host` pagine non ne
prende di nuove; con `crawl.prefer_recent` e `crawl.renew_full_sites` (attivi per
predefinito) una pagina più recente può però sostituirne una vecchia. Le regole:

- *ammissione:* una pagina entra in un sito pieno solo se ha una data nota prima
  di scaricarla (`lastmod` della sitemap, data della voce del feed o data
  nell'indirizzo) e questa è più recente, di almeno `crawl.renew_min_gap_days`
  giorni, della pagina datata più vecchia del sito. Scaricata la pagina, vale la
  data di pubblicazione che dichiara, se c'è: se non basta più, la pagina non si
  archivia (motivo «limite raggiunto»). Le pagine senza data non entrano;
- *sostituzione:* archiviata la nuova, esce dall'archivio la pagina più vecchia
  del sito fra quelle con una data (pubblicazione dichiarata, altrimenti data
  nell'indirizzo; a parità, quella scoperta prima). Le pagine senza data (home,
  sezioni, pagine sempre valide) non escono mai. Il sito resta a `max_per_host`
  pagine; le pagine tolte compaiono in Pulizia con il motivo «sostituita da una
  più recente» e spariscono dall'indice al prossimo `index --new`;
- *misura:* ogni crawl tenta al più `crawl.renew_per_host` sostituzioni per sito,
  le più recenti per prime, con le stesse regole di sempre (robots.txt,
  `noindex`, testo minimo, pausa fra le richieste). Le candidate arrivano dai link
  delle pagine visitate, dalle sitemap e dai feed (anche quelli letti da
  `refresh`); alla ripresa di un crawl passano dal rinnovo anche gli indirizzi
  ancora in coda dei siti pieni.

Una sostituzione non fa crescere l'archivio, ma segue `max_pages` come ogni altra
visita: raggiunto il limite, il crawl visita solo i siti segnalati, quindi si
rinnovano solo quelli.

**Feed dei siti segnalati.** Con `crawl.suggested_feeds` (attivo per predefinito),
alla prima visita di un sito segnalato, dopo robots.txt e sitemap, il crawler legge
la home page (se robots.txt lo permette) e ne prende i feed dichiarati
(`<link rel="alternate">` RSS o Atom dello stesso sito); se non ce ne sono prova i
percorsi di `crawl.feed_paths` (`/feed`, `/rss`, `/feed.xml`…). Legge al più
`crawl.feed_max_per_site` feed e `crawl.feed_max_items` voci per feed, una
richiesta alla volta con la pausa del sito. Le voci, le più recenti per prime,
vanno in coda subito dopo la pagina segnalata; in un sito pieno passano dal
rinnovo. I feed trovati restano nell'archivio e `refresh` li rilegge.

**Lingua delle pagine.** La lingua di ogni pagina e documento (per le quote per
lingua del crawl, il filtro `lang:`, i doppioni tradotti, le mediane della
qualità) si riconosce dal titolo e dall'inizio del testo con il modello
[fastText `lid.176`](https://fasttext.cc/docs/en/language-identification.html)
(176 lingue, file quantizzato `lid.176.ftz` di circa 1 MB, letto in Rust puro
dalla libreria `fasttext-pure-rs`, senza C++). Il modello non sta nel codice:
`scandaglio model language` lo scarica in `data/models/lid.176/` (con ripresa,
controllandone dimensione e SHA-256); con `crawl.lang_model = "fasttext"` lo
scaricano da soli crawl, aggiornamento e Kiwix se manca. Con `"auto"` (il
predefinito) si usa se c'è, altrimenti si resta su
[whatlang](https://github.com/greyblake/whatlang-rs), con un solo messaggio nel
registro; `"whatlang"` lo esclude. Se la probabilità della risposta di fastText
è sotto `crawl.lang_min_prob` (0,5) vince la lingua dichiarata dalla pagina
(attributo `lang` di `<html>`), se c'è. Le pagine già in archivio tengono la
lingua di prima finché non si riscaricano. Su un campione di prova di 171 frasi in
12 lingue (it, en, fr, de, es, pt e altre sei), le 147 brevi (fino a 60
caratteri, come titoli e voci di menu) sono riconosciute al 96% da lid.176
contro l'80% di whatlang (che confonde spesso spagnolo e portoghese, o prende
«About us» per francese); i testi lunghi al 100% da entrambi. Non costa di più:
circa 0,15 ms per pagina su un core (fastText legge i primi 2000 caratteri;
whatlang sui suoi 5000 circa 0,2 ms), meno di 3 MB di memoria e 10 ms per
caricarlo. Il modello lid.176 è di Facebook AI Research, distribuito con licenza
[CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/) (A. Joulin,
E. Grave, P. Bojanowski, T. Mikolov, *Bag of Tricks for Efficient Text
Classification*, 2016).

## Buona educazione del crawler

Si presenta con `crawl.user_agent` (predefinito `ScandaglioBot/1.0`), rispetta
`robots.txt` (anche `Crawl-delay`, fino a `crawl.max_crawl_delay_secs`),
`noindex`/`nofollow` e i link `rel=nofollow`, fa una sola richiesta alla volta
per sito con almeno `crawl.delay_ms` di pausa, e scarica al massimo
`crawl.max_page_kb` per pagina. Anche la ricerca dei feed dei siti segnalati e le
sostituzioni nei siti pieni passano da robots.txt e dalla stessa pausa. Il
lavoro `images` scarica le immagini con lo stesso User-Agent, rispetta
robots.txt (e il suo `Crawl-delay`), una alla volta per sito con almeno
`images.delay_ms` di pausa, al massimo `images.max_kb` per immagine.

## Prossimi passi

Le idee per gli sviluppi futuri, con priorità e stima del lavoro, sono in
[ROADMAP.md](ROADMAP.md).

## Licenza

Copyright © 2026 Antonio Sanna e chi ha contribuito.

Scandaglio è software libero: si può ridistribuire e modificare secondo la
[GNU Affero General Public License](LICENSE) pubblicata dalla Free Software
Foundation, versione 3 o (a scelta) una versione successiva
(`SPDX-License-Identifier: AGPL-3.0-or-later`, in testa a ogni file sorgente).
È distribuito nella speranza che sia utile, ma SENZA ALCUNA GARANZIA; per i
dettagli vedere il testo della licenza.

**Chi lo offre in rete.** La sezione 13 dell'AGPL chiede di offrire il codice
sorgente a chi usa il servizio attraverso la rete. Scandaglio lo fa da sé: in
fondo a ogni pagina c'è il link «Codice sorgente», che porta a
`server.source_url` (l'indirizzo del proprio repository, da indicare in
Configurazione se si modifica il programma) o, se vuoto, alla pagina `/license`
con la licenza e il testo completo (`/license.txt`). La nota in fondo alla home
(`ui.home_notice`, una riga per lingua: «it: …», «en: …», e una riga senza codice
per le altre) e la riga del copyright (`ui.copyright`) si scelgono in
Configurazione.

**Dati, modelli e librerie di terzi.** Restano sotto le loro licenze (OpenStreetMap
ODbL, GeoNames, ESA WorldCover e AGEA CC BY 4.0, contenuti Kiwix secondo i
progetti d'origine, modelli scaricati con le loro licenze, librerie Rust MIT,
Apache-2.0, BSD e simili): l'elenco è in [THIRD-PARTY.md](THIRD-PARTY.md). Il
repository non contiene dati né modelli, a parte la piccola testa del
classificatore di qualità (addestrata su FineWeb-C, ODC-By 1.0): si scaricano
all'uso, dalle fonti originali.

**Contribuire.** Vedi [CONTRIBUTING.md](CONTRIBUTING.md); per le vulnerabilità
[SECURITY.md](SECURITY.md).

## Problemi comuni

- **Un sito segnalato non entra.** Guardare il motivo nella pagina
  Segnalazioni. Molti siti WordPress hanno attiva l'opzione «Scoraggia i
  motori di ricerca» (Impostazioni → Lettura), che mette `noindex` su ogni
  pagina: Scandaglio la rispetta, come Google.
- **«Il sito non risponde».** Il crawler non riesce a connettersi: server
  spento, firewall o instradamento. Resta in coda e si riprova al crawl
  successivo.
- **Errori DNS a raffica.** Il crawler riprova robots.txt e pagine fino a 3
  volte con pause crescenti; se continuano, ridurre `crawl.concurrency`.
- **La panoramica AI non compare.** Controllare `ai.enabled` e la chiave
  (amministrazione, Configurazione); gli errori sono nel registro del server,
  senza mai la chiave.
