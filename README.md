# Scandaglio

A general-purpose, multilingual, **privacy-respecting** search engine written in
Rust: crawler, Common Crawl import, index, ranking, semantic search, AI overview
and web interface in a single executable, with a separate administration
service. **It tracks nothing**: no tracking cookies, no analytics, no profiles,
no searches in the logs, no external resources.

*Leggi in italiano: [README.it.md](README.it.md).*

Free software under the [GNU AGPL-3.0-or-later](LICENSE) license: see
[License](#license) below.

[![CI](https://github.com/atsanna/scandaglio/actions/workflows/ci.yml/badge.svg)](https://github.com/atsanna/scandaglio/actions/workflows/ci.yml)
Version 1.0.1 · [releases](https://github.com/atsanna/scandaglio/releases)

**Try it:** <https://scandaglio.org>. The demo runs on a modest machine with
few resources, so answers (the AI overview above all) can be slow.

| Home page | Search with AI overview |
|---|---|
| [![Home page](docs/screenshots/home.png)](docs/screenshots/home.png) | [![Search results with the AI overview](docs/screenshots/search.png)](docs/screenshots/search.png) |
| **Maps** | **Maps in 3D: terrain, buildings and points of interest** |
| [![Map of the centre of Rome](docs/screenshots/maps.jpg)](docs/screenshots/maps.jpg) | [![3D view of the Colosseum with terrain, buildings and points of interest](docs/screenshots/maps-3d.jpg)](docs/screenshots/maps-3d.jpg) |

**Maps in 3D over aerial imagery** (AGEA orthophotos, 20 cm):

[![3D view of the centre of Rome over aerial imagery, with terrain, buildings and points of interest](docs/screenshots/maps-3d-satellite.jpg)](docs/screenshots/maps-3d-satellite.jpg)

## Privacy: nothing is tracked

- **No tracking.** No tracking cookies, no third-party analytics, no ads, no
  user profiles. The only cookie holds the preferences you choose (language,
  theme, SafeSearch…) and stays in your browser.
- **Searches are not stored.** They are not written to the server logs: they
  stay a few minutes in memory, in the cache of repeated searches, and then
  disappear. The per-minute search limit keeps IP addresses in memory only,
  for one minute.
- **Your browser talks only to this server.** Pages, fonts, icons, scripts
  and maps (tiles included) are served from here, and the Content-Security-Policy
  forbids loading anything from other domains. Image thumbnails and the weather
  are fetched by the server, so the original sites see neither your IP address
  nor your search. Result links carry no referrer.
- **Local AI possible.** With a local model (Ollama, included in the Docker
  setup) the AI overview sends nothing outside the server; with an external
  service only the question and page excerpts go to it, never your IP address
  or cookies.
- **Self-hosted.** One program on your own server: no third-party cloud
  services, no data sold or shared. The "How to search" page of every
  installation explains all this to its users.

## Usage

Ready-made Linux x86_64 executables are attached to each
[release](https://github.com/atsanna/scandaglio/releases); to build from source
you need Rust (stable, edition 2024) and a C compiler:

```bash
git clone https://github.com/atsanna/scandaglio.git && cd scandaglio
./dist.sh                    # builds and prepares dist/: executable, scandaglio.toml, seeds.txt
cd dist
./scandaglio serve           # public search: http://127.0.0.1:8077
./scandaglio admin           # administration (local only): http://127.0.0.1:8078
```

`dist/` is self-contained: executable, configuration and data travel together.
Run `./dist.sh` again after every code change; it only updates the executable.
All jobs can also be started from the administration ("Crawl and index"); from
the command line (the Italian command names of earlier versions, such as
`aggiorna` or `vettori`, still work as aliases; so do the old Italian page
addresses, such as `/impostazioni`, which redirect to the English ones):

| Command | What it does |
|---|---|
| `crawl` | crawls the web from `seeds.txt` and from suggested sites; Ctrl-C stops it, the next run resumes |
| `import all` | imports pages from Common Crawl (WET files): up to `import.max_files` files of the collection, skipping those already imported. Also `import latest`, a path or a URL |
| `index` | rebuilds the index from the archive, in blocks (constant memory) |
| `index --new` | updates the index without rebuilding it: adds new or refetched pages, removes those that left the archive (seconds instead of minutes; PageRank and duplicates stay as of the last rebuild) |
| `vectors` | computes the semantic vectors of new or changed pages, at low priority; at the end it redoes similar sites and quality scores |
| `images` | with `images.enabled`: downloads the new images of indexed pages and computes their vectors, at low priority, so they can be searched by content (see "Images searched by content") |
| `quality` | redoes the text quality scores from the semantic vectors (a few seconds); `quality --train esempi.jsonl` trains a new head (see "Text quality") |
| `refresh` | rechecks old pages, reads feeds, cleans up pages and sites that have disappeared |
| `model` | downloads the semantic model multilingual-e5-small (about 470 MB), with `rerank.enabled` the reranker (another 470 MB) and the fastText lid.176 language model (about 1 MB, if `crawl.lang_model` is not `whatlang`), with `images.enabled` the SigLIP 2 image–text model (about 1.5 GB); `model semantic`, `model reranker`, `model language` or `model images` for just one |
| `lists` | downloads the external lists into `data/liste/`: UT1 adult sites for SafeSearch and EasyPrivacy third-party trackers; `lists safesearch` or `lists tracker` for just one |
| `langs` | copies the translation catalogues into `lang/` to correct them or add languages |
| `maps` | downloads the chosen map packages into `data/mappe/` (OpenStreetMap tiles, GeoNames places, MapLibre and fonts) and removes those no longer chosen; `--redownload` downloads the existing ones again too; `maps tiles`, `maps places`, `maps files` for a single part |
| `mcp` | MCP server on stdin/stdout for Claude and other assistants (see below) |
| `compact` | compresses the archive, trims the URL queue (per site and in total, `crawl.max_frontier`), VACUUM |
| `search …` | search from the command line, with semantics and reranker like the server |
| `evaluate` | measures ranking on the test set (`data/valutazione.toml`) and compares several configurations; `--check` only checks that the expected results are in the index (see "Ranking evaluation") |
| `init` | creates configuration and seeds next to the executable if missing |

The public server picks up a rebuilt index, updated vectors, site weights and
changed configuration on its own, within 5 seconds and without a restart.

**Page text lives only in the archive.** The index searches the text and the
internal headings of pages but does not store them: it stores only the short
fields (URL, title, description, language, dates, structured data, images).
When the text is needed it is read from `crawl.db` (column `body_z`, compressed
with zstd), only for the pages that use it and with a single query: snippets of
the results shown, "People also ask" and the featured answer from the top
results, reranker passages, the Wikipedia panel, similar pages, cached copy, AI
overview sources, the MCP `get_page` and vector computation. Reading adds less
than a tenth of a millisecond per page; search is actually faster, because the
stored documents are six times smaller. A page refetched after indexing shows
the new text in its cached copy; a page that left the archive but not yet the
index shows its description. An index built before this change still stores
the text and works as always (`index --new` also updates it with the schema
it has): to free the space, about 2.2 KB per page (2 GB per million pages), a
full rebuild with `scandaglio index` is needed.

## One million pages

The reference index has about one million pages: most from Common Crawl (about
18,000 pages per 60 MB WET file, deleted after import), the rest from the
crawler, which brings freshness, links for PageRank and the suggested sites.
Measurements on this computer (i9-9880H, 61 GB of RAM):

| | |
|---|---|
| disk space | about 12 KB per page: archive 3.9 GB and index 5.8 GB at 876,000 pages; with the text only in the archive the index shrinks by about 2.2 KB per page (6.2 → about 4.2 GB at 938,000 pages) |
| import | about 8 s per WET file |
| indexing | 7.5 minutes for 876,000 pages, about 550 MB of memory |
| semantic vectors | 13–20 per second: about 14 hours the first time, then only new pages |
| search | 0.25–0.5 s (0.6 ms if already cached) |
| text quality | 938,000 scores in 1–3 s and 40 MB of memory, from the vectors already computed |
| reranker on the CPU | 30 results in about 0.8–1 s with 64-token passages, 1.6–2 s with 128 (measured with the CPU already busy) |
| image vectors | on the CPU 0.25–0.5 s per image, on the graphics card (Quadro RTX 3000) about 20 ms; 1.5 KB per image on disk and in memory (see "Images searched by content") |
| crawl memory | about 2.6 GB with 1 million stored pages, 2 million queued addresses and 320,000 known sites (measured on a k3s cluster); it grows with known addresses and sites, not with stored pages |
| search memory | about 2.2 GB at rest per `serve` process at one million pages (index, semantic model and vectors: 368 MB of vectors per million pages) |

**Many pages, little memory.** On a machine with little memory (or in a
container with a memory limit) set `admin.one_job_at_a_time = true`: the crawl
(about 2.6 GB at the sizes above) and the vector computation (semantic model and
index, 1.5–2 GB) then never run together. With `crawl.max_pages_per_run` (for
example 200000) each crawl stops after that many new pages and the index and
vectors are updated, so with the daily scheduled crawl the index grows every
night instead of only when `crawl.max_pages` is reached.

**Restarting a crawl with many known sites.** The crawler keeps the robots.txt
of each site in the archive for `crawl.robots_cache_hours` (24) and reads the
sitemaps again only every `crawl.sitemap_every_days` (7): a crawl that starts
again begins fetching pages at once. Sites still to get to know use at most half
of `crawl.concurrency`, and a site that does not answer is retried after 10,
then 20 minutes (`crawl.unreachable_retries`) before its pages are set aside
until the next crawl.

## Configuration

All options live in `scandaglio.toml`, with comments, and can also be changed
from the administration's **Configuration** page, which rewrites the file
keeping comments and formatting and checks the values before saving. The
defaults are those of the example file built into the executable: an option
removed from the file goes back to its default. The file is looked for next to
the executable, then in the current directory (`--config` points to another
one); relative paths are relative to its directory.

| Section | Contents | When it applies |
|---|---|---|
| (at the top) | data directory | on restart |
| `[crawl]` | total and per-site pages, parallelism, delays, depth, per-language quota, preferred languages, suggested sites, User-Agent, size limits, per-site queue, recent pages, renewal of full sites, feeds of suggested sites, tracker counting and its list, language detection (fastText or whatlang) and its threshold | from the next crawl |
| `[refresh]` | age of pages to recheck, cleanup thresholds, feeds | from the next refresh |
| `[index]` | memory, threads, pages per block, PageRank, near-duplicates | from the next indexing |
| `[search]` | results per page and per site, field weights, PageRank, news and recent pages, translated duplicates, tracker penalty, weight of text quality | immediately |
| `[semantic]` | on/off, batches, priority, semantic search thresholds | immediately / from the next computation |
| `[quality]` | text quality classifier: on/off, head to use, minimum pages for a language's median | from the next score computation; per-language medians immediately |
| `[rerank]` | reranker: on/off, model, results reread, passage tokens, batch, weight, maximum time, reranks in parallel | immediately; a new model on restart |
| `[images]` | images searched by content: on/off, model, images per run, size limits, sites in parallel and delay, batch, retries, similarity threshold, candidates, weight in the fusion | immediately for search; from the next computation for vectors |
| `[eval]` | ranking evaluation: configurations to compare, runs kept | from the next evaluation |
| `[profiles]` | ranking profiles: on/off, default profile, options profiles cannot change | immediately |
| `[import]` | Common Crawl collection, number of files, per-language quota | from the next import |
| `[ai]` | AI overview: provider, model, key, limits | immediately |
| `[server]` | address, HTTPS, cache, per-IP limit, compression, images | immediately; address and HTTPS on restart |
| `[gpu]` | graphics card for vectors: auto/gpu/cpu, card number, minimum memory | from the next vector computation |
| `[mcp]` | configuration tools in the MCP server, characters per page | at the next start of the MCP server |
| `[ui]` | default interface language, use of the browser language, home page effect (`home_effect`: nautical chart, wave, particles, searches, none; searchers can pick another one, and the light or dark theme, from the home page's "Appearance" button or in the settings) | immediately |
| `[admin]` | administration address | on restart |

**AI key.** In the `ai.api_key` field (masked in the panel; the file is saved
readable only by its owner), or in an environment variable named by
`ai.api_key_env`, or in a `.env` file next to `scandaglio.toml` with the line
`ANTHROPIC_API_KEY=…`. For a local model: `provider = "openai"`,
`base_url = "http://localhost:11434/v1"` (Ollama), `model = "…"`, empty key.

**Graphics card.** Computing semantic vectors (and image vectors) can use an
NVIDIA card (section `[gpu]`: `mode` = auto, gpu or cpu; `device` = card
number). CUDA support lives in the `scandaglio-cuda` variant, which `dist.sh`
builds next to `scandaglio` only if the CUDA Toolkit (`nvcc`) is installed,
because it links against the CUDA libraries and would not start where they are
missing. The Configuration page shows the detected cards (via `nvidia-smi`),
free memory, whether the variant is present and where vectors will run; if the
card, the variant or memory is missing the CPU is used, and the batch adapts to
free memory. Installing the toolkit on Ubuntu: `sudo apt install nvidia-cuda-toolkit`.

**HTTPS.** `server.tls_cert` and `server.tls_key` with the paths to the PEM
files; when empty, the server speaks HTTP (for example behind nginx or Caddy,
with `server.trust_proxy = true` for the per-IP limit).

## Administration

A separate service that must not be exposed: it listens only on local addresses
(unless `admin.allow_remote = true`); from another computer an SSH tunnel or a
VPN is better. It communicates with the public server only through the files in
the data directory.

**Password.** Set (or change) it on the server with `scandaglio password`, which
asks for it twice without echoing it (or reads it from one line of stdin, for
scripts; at least 10 characters) and saves only its Argon2id hash in the
`admin-password` file in the data directory, readable only by its owner;
`scandaglio password --remove` removes it. With Docker:
`docker compose exec admin /opt/scandaglio/entrypoint.sh password`. With a
password set, every page asks you to sign in: the session lasts
`admin.session_hours` hours (12 by default) in an `HttpOnly`, `SameSite=Strict`
cookie (`Secure` over HTTPS), "Sign out" ends it, changing the password ends all
sessions; from the third wrong attempt there are increasing waits (up to 15
minutes). Without a password the administration stays open as before only on a
local address (the Overview reminds you); with `admin.allow_remote = true` it
shows only the page explaining how to set one.
Archive counts (millions of rows) are recomputed in the background every 2
minutes: Overview and Sites show the latest snapshot and the time it was taken.

| Page | What it does |
|---|---|
| Overview | pages, sites, languages, last indexing, crawler archive, runs, third-party trackers (pages counted, with and without trackers, the most common), text quality (pages with a score, median, pages per band); disk space: the data directory split by part (index, maps, archive, models, vectors…), the directories in `admin.disk_dirs` (default `ollama`) and free space, updated every 2 minutes |
| Sites | archived and indexed pages, average PageRank, weight of each site; "Refetch the site" removes its pages and fetches it again from scratch (newest first), then the index updates itself |
| Site weights | promotes (> 1), demotes (< 1) or excludes (0) a site and its subdomains, with preview |
| Suggestions | approves, rejects or adds sites to index; shows why a site is not indexed yet |
| Cleanup | pages and sites under watch, removals |
| Shortcuts | `!bang` shortcuts: key, name and search URL (`{q}` the query, `{lang}` the language) |
| Profiles | ranking profiles: list with the rules in brief, add, edit and delete, preview of a search without and with the profile (top 10 side by side), evaluation of the profile on the test set |
| Crawl and index | jobs in two lanes: main (crawl, import, index, lists, one at a time) and background (vectors, image vectors, quality scores, maps, evaluation); logs in `data/logs/`. Jobs are separate processes (in their own group): Ctrl-C on the administration does not interrupt them |
| Evaluation | test set for ranking: averages of the latest runs, search-by-search comparison between two runs or configurations (menus A and B, differences in green and red), adding, editing and deleting searches and expected results, starting a new run |
| Configuration | all options |

**Schedule.** In "Crawl and index" the "Schedule" box shows, for each job
(crawl with updated index, refresh, vectors, image vectors, quality scores, map
packages, SafeSearch and tracker lists), when it is scheduled, and its next and
last start. Times and days are chosen directly in that box (hour menu, day
checkboxes, "Save the schedule"; no day = every day) or in Configuration →
Schedule (`[schedule]`, with the time zone): the administration runs them, so it
must stay on. A job whose lane is busy (or while a manually started crawl holds
the archive) starts as soon as it is free; if the administration was off at the
scheduled time, the job starts as soon as it comes back on the same day. The
last start day of each job is stored in `data/pianificazione.json`. No system
cron to configure.

Behind a proxy that serves it under the public site (for example Traefik on
`/admin`, see "Running with Docker"), set `admin.base_path = "/admin"`: the
administration adds the prefix to its links and redirects.
`admin.public_url` is the address of the public site, for links to cached
copies.

**When suggestions are picked up.** Approving a suggestion (or adding one)
starts a crawl by itself, which then updates the index with only the new pages
(`index --new`) and computes their vectors: within a few minutes the site is
searchable. If a crawl is already running, it picks the suggestion up within a
minute (the crawler checks every minute) and puts it at the front of the queue;
if another job is running, the crawl starts as soon as that one finishes. Turn
it off with `admin.auto_crawl_suggestions = false`. The suggested page is
fetched (or fetched again) and the site is visited first, up to `max_per_host`
pages, even beyond `max_pages`. On its first visit to the site the crawler also
looks for its RSS and Atom feeds (`crawl.suggested_feeds`, see "How it works"):
the feed entries join the queue right after the suggested page, so the newest
articles arrive first even without a sitemap. If the site already has
`max_per_host` pages, the newest entries can take the place of its oldest pages
(renewal of full sites). It becomes "indexed" when the page is archived; it
appears in the results after the next indexing.
Once `max_pages` is reached, a crawl visits only suggested sites and stops when
none are left: suggestions approved afterwards wait for the next crawl started
(from the administration or with `scandaglio crawl`), and each suggested site
can add up to `max_per_host` pages beyond the limit.
If the page is not archived, the reason appears under the suggestion: the page
asks for `noindex`, the site does not respond, an HTTP response other than 200,
a DNS or network error, robots.txt, text too short, page limit reached.

## Backup and restore

`scandaglio backup` saves into a single file
(`backup/scandaglio-YYYYMMDD-HHMMSS.tar.zst`, next to the configuration;
`backup.dir`) what cannot be rebuilt:

- the crawler archive (`crawl.db`) and the administration settings
  (`settings.db`), copied with SQLite's `VACUUM INTO`: consistent, compacted
  copies even while the crawler is writing;
- the configuration (`scandaglio.toml`, `scandaglio.docker.toml`, `seeds.txt`)
  and the state files (`valutazione.toml` and the evaluation runs,
  `profili.toml`, `pianificazione.json`, AI overview votes, Kiwix state,
  imported WET files);
- with `--full` (or `backup.full = true`) also the index, vectors, quality
  and similar sites, to start again without recomputing.

Maps, models and Kiwix files are not included: they are downloaded again. A
manifest inside the archive holds the size and SHA-256 hash of each file; the
last `backup.keep` backups (7) are kept. It is scheduled like the other jobs
(`schedule.backup_at`, `schedule.backup_days`).

`scandaglio restore <file>` extracts the backup into a working directory and
**verifies** it (hashes of all files, `PRAGMA quick_check` of the databases)
without touching anything; with `--yes` it then puts the files back in place.
Files that were there are not deleted: they go to `prima-del-ripristino-<data>/`
next to the data. The restore takes the lock of the writing jobs (it does not
start if one is running); if the backup did not contain the index, it must be
rebuilt (`scandaglio index`, then `scandaglio vectors`); finally restart the
server and the administration (`docker compose restart`) so they read the
restored files.

In the administration, **Crawl and index → Backup**: list of backups with date,
size and type, "Back up now" (full too), and for each one "Verify" and
"Restore" (with confirmation; after the restore the index rebuild starts by
itself if needed).

## Kiwix content (offline Wikipedia)

Wikipedia and the other Wikimedia projects (Wikivoyage, Wiktionary, Wikiquote,
Wikisource, Wikibooks, Wikiversity, Vikidia), the Stack Exchange sites (Stack
Overflow, Math, TeX, Super User, Ask Ubuntu…), the DevDocs documentation and
sites archived with zimit can be imported from [Kiwix](https://kiwix.org) ZIM
files, instead of fetching them page by page: the crawler stops at 200 pages per
site and Wikimedia asks not to crawl massively. In the administration,
**Crawl and index → Kiwix content**: "Read the catalogue" reads the Kiwix OPDS
catalogue (afterwards it is reread by itself once a day, in
`data/kiwix/catalogo.json`); two menus filter by language and project, and in
the list you choose the packages, with variant ("no pictures", "introductions
only", "with pictures"), size, entries and date. "Save and import" writes
`kiwix.packages` and starts `scandaglio kiwix`, then the index update and the
vectors:

- it downloads new packages, or those with a newer version, from a nearby
  mirror, with resume, and verifies the SHA-256 hash published in the metalink;
- it imports the entries (not the redirects) with their real URL
  (`https://it.wikipedia.org/wiki/Roma`), the text read by the same parser as
  fetched pages and, in place of the description Wikimedia does not have, the
  beginning of the text; the entry's images (alt text and caption) go into the
  Images tab with a local URL `/offline/<pacchetto>/…`: thumbnails are read from
  the ZIM file, without downloading anything; entries that disappeared in the
  new version are removed;
- it removes the pages of packages no longer chosen.

Package pages have the origin `kiwix:<pacchetto>` (`urls.origin`): they are in
the archive and in the index but **do not count** towards the page limit, the
per-language quota or the per-site limit, and `refresh` does not recheck them
on the sites (they are updated with the new package). An entry already found by
the crawler becomes part of the package, without duplicates. The state of the
imported packages is in `data/kiwix/stato.json`.

**Read offline**: with `kiwix.keep_files = true` (the default) the ZIM files
stay in `data/kiwix/` and in the results the package entries have the "Read
offline" link, which opens the entry read from the file at
`/offline/<pacchetto>/<voce>`, with its style and internal links: the page comes
from this server, the original site receives no requests, and the entry can be
read even if the server is not connected to the internet (local network,
isolated installation).

URLs by file type ("Scraper" metadata): mwoffliner (Wikimedia)
`https://<Source>/wiki/<voce>`; sotoki (Stack Exchange) `https://<sito>/<percorso>`
with the site taken from the package name, questions only (not user and tag
pages); devdocs2zim `https://devdocs.io/<documentazione>/<pagina>`;
warc2zim/zimit `https://<percorso>` (the path starts with the domain). The type
in the catalogue is recognised from the download directory
(`/zim/stack_exchange/`, `/zim/devdocs/`, `/zim/zimit/`…). Gutenberg, iFixit,
videos (TED, Khan Academy) and maps are not imported.

Sizes (December 2026 catalogue): Italian Wikipedia without pictures 10.8 GB
(about an hour of import at 460 entries per second), introductions only 3.5 GB;
Italian Wikivoyage 0.1 GB; English Wikipedia without pictures 52.7 GB; Stack
Overflow 115 GB, Math Stack Exchange 7.4 GB, Ask Ubuntu 2.8 GB. Files are read
with the `zim` crate (pure Rust, zstd and xz).

### Offline mode

From the Kiwix box in "Crawl and index" (or with `kiwix.offline_mode = true`)
Scandaglio becomes a library of the downloaded packages: search covers only
their pages, results, AI overview sources and images open the offline copy
(`/offline/<pacchetto>/…`) instead of the original site, and the figures on the
home page and in the statistics count only those pages. Useful on a network
without internet, in a school or in a reference library. Package pages are
flagged in the index: the first time it is turned on, if the index comes from an
earlier version, it rebuilds itself (a few minutes). Turning it off goes back to
searching the whole index, with the "Read offline" link next to package entries.

## Maps

The **Maps** tab (`/maps`) searches for places and shows them on a vector map,
entirely served by our own server: no requests to external map servers.

- **Packages**: one per country (31 in the catalogue, from Italy to Tunisia),
  chosen in the administration (Crawl and index → Map packages, or
  `maps.packages`). The tiles are OpenStreetMap in the Protomaps v4 schema,
  extracted from the latest planet build (`maps.planet` empty) with range
  requests, without downloading the whole planet: `data/mappe/tiles/<COUNTRY>.db`
  up to `maps.max_zoom` (15: roads, buildings, points of interest), plus
  `tiles/world.db` with the world up to `maps.world_max_zoom` (6). Italy is
  about 2.1 million tiles, 5.2 GB, downloaded in about ten minutes.
- **Limits**: the map does not go beyond the bounding box of the downloaded
  packages (with a little margin) and place search shows only their countries.
- **Places**: GeoNames, the files of the chosen countries (with the
  microstates they contain: San Marino and Vatican City with Italy), with
  full-text search on names, names without accents and alternate names; exact
  matches first, then the country of the interface language, then the most
  populous cities.
- **Satellite** (`maps.satellite`, or the checkbox in the packages box): the
  ESA WorldCover Sentinel-2 2021 mosaic (10 m, up to zoom 14, CC BY 4.0), read
  with range requests from the public `esa-worldcover-s2` bucket and converted
  with GDAL (`gdal-bin`, already in the Docker image) into
  `tiles/sat-<COUNTRY>.mbtiles`, WEBP tiles transparent where there is no data.
  The map's **Satellite** button shows them under roads and labels (hybrid
  view). For Italy about 30 GB read, a few GB on disk, more than an hour;
  `scandaglio maps satellite` does only this part. Imagery from commercial
  services (Google, Bing, Esri, Mapbox) and the old PCN orthophotos cannot be
  stored or hosted: they are not used.
- **Newer maps notice** (`maps.update_check`, `maps.update_days` = 30): once a
  day the administration compares the local copies with the sources (the
  Protomaps planet build recorded in the archives, the date of the Geofabrik
  address extracts, the GeoNames files, the AGEA flight list) with a few
  lightweight requests and writes the result to `mappe/aggiornamenti.json`. If a
  source is newer than our copy by at least `update_days` days (builds and
  extracts come out every day), the Overview shows a notice saying what to
  update, with a pointer to Crawl and index → Map packages. WorldCover and the
  terrain do not change and are not checked.
- **AGEA orthophotos** (aerial photos from the 2022–2024 flights, 20 cm
  originals): since 26 August 2026 they are CC BY 4.0 (legal notes of the AGEA
  GeoPortale, "high-value datasets" under EU regulation 2023/138). They are
  prepared with `tools/ortofoto.py` from MindEarth's national copy on
  source.coop (Zarr v3 in Web Mercator, level 0 = zoom 18, downloadable without
  credentials), without putting load on the AGEA servers: the script cuts the
  WebP tiles of the maximum zoom in the requested bounding box, skips the sea
  and builds the lower zooms by downscaling them. It runs on a machine with
  many CPUs (packages `zarr>=3 obstore numpy pillow`), then the file is copied
  to `tiles/orto-<COUNTRY>.mbtiles`:

      # on the powerful machine, one region at a time in the same working archive:
      python3 tools/ortofoto.py lavoro.mbtiles 11.44 40.78 14.03 42.84 --delta delta-lazio.mbtiles
      # here, after copying the delta into tiles/:
      python3 tools/ortofoto.py orto-IT.mbtiles --unisci delta-lazio.mbtiles --pota sat-IT.mbtiles

  The blocks follow a grid shared by all regions, so parts already done by a
  neighbouring region are skipped; the low zooms are redone only where
  something changes and the delta contains only the new or redone tiles.

  At the end the script **verifies the zooms**: each one between the minimum
  and the maximum must be present, with a tile for every group of children in
  the zoom above; it also counts tiles with transparency (coast, edges, gaps)
  and exits with an error if something does not add up, in which case the
  archive must not be installed. With `--pota` it then removes from the
  WorldCover satellite layer the tiles entirely covered by an orthophoto at the
  same zoom: what remains is open sea, edges and areas not yet covered (they
  can be recovered with `scandaglio maps satellite`). The server shows the
  orthophotos with the Satellite button, from zoom 0, above WorldCover and only
  in the bounding box they cover; from afar the open sea takes a single dark
  colour (the frames along the coast would leave lighter squares), up close you
  see the real sea. It also works with orthophotos alone, without WorldCover.
  Campania at zoom 17: about 1100 blocks, 35 minutes on 32 CPUs, 4.3 GB. Real
  sharpness 40–60 cm (the copy comes from the public AGEA tiles); different
  years per region, hence colour seams; Basilicata is blurrier. AGEA itself has
  a few strips without imagery (its service returns empty tiles for all years
  and zooms): WorldCover stays there.
- **Searchable points of interest**: from the same OSM file as the addresses,
  the points with a name or a brand and a category (amenity, shop, tourism,
  leisure, historic, office, craft, healthcare) are kept, with search words for
  the category in the six languages: "distributore esso la caletta" (an Esso
  filling station in La Caletta) finds the Esso station (fuel → distributore,
  benzina, carburante, Tankstelle…). If the words are not enough, the last one
  or two are tried as a GeoNames place and the rest is searched within about 15
  km. The exact name of a place comes before points of interest.
- **Names in the interface language**: together with the places, the GeoNames
  alternate names per country are imported too (Roma, Rome, Rom…), used in the
  results and in the municipality added to "Search the web".
- **Addresses** (`maps.addresses`): with a house number in the query ("via Roma
  10 Cagliari", "corso Vittorio Emanuele 23/b") the Maps tab finds addresses
  first, then places. They come from Geofabrik's per-country OpenStreetMap
  extracts (ODbL): the .pbf file is downloaded, street, house number, city,
  postcode and coordinates (nodes and buildings) are kept in
  `addresses/<COUNTRY>.db` with full-text search, then it is deleted (Italy: 4.65
  million addresses, 405 MB). Whole words count before prefixes, and the same
  house number appears only once; if the whole query finds nothing (a quarter of
  OSM addresses have no city), the last words are tried as a GeoNames city and
  the street is searched within about 15 km. `scandaglio maps addresses` does
  only this part.
- **3D view**: **3D buildings** tilts the map and raises the buildings to the
  height in the OSM data (8 m if missing), with walls darker at the bottom,
  light from almost directly above and a soft ground shadow around the base
  (`maps.shadow_3d`, 35%; 0 removes it); **Terrain**, if the terrain has been
  downloaded (`maps.terrain`), raises mountains and hills with hillshading. When
  both are on, the buildings sit on the terrain. The terrain comes from the AWS
  Open Data "Terrain Tiles" (EU-DEM Copernicus, SRTM and GMTED2010 USGS, ETOPO1
  NOAA, attribution on the map) up to `maps.terrain_max_zoom` (11, about 75 m
  per pixel), in `tiles/dem-<COUNTRY>.mbtiles`; `scandaglio maps terrain` does
  only this part.
- **Layers**: at the bottom left, as in the best-known map apps, a box with the
  **Satellite** preview (it becomes **Map** when satellite is on); hovering over
  it with the mouse (or on the first tap) opens the panel, which closes again
  when you leave it, with **Terrain** (terrain in 3D, shaded, from elevation
  data), Points of interest, House numbers, **3D buildings** (only the raised
  buildings; with Terrain on they rest on the terrain) and **Labels**: with
  satellite on, this is the hybrid view; with labels off, only the satellite
  image remains. At the bottom right, in the style of the best-known map apps:
  compass, location and zoom in rounded white buttons, then the scale and the
  credits in a pill with "© OpenStreetMap" always visible and the other sources
  (AGEA, ESA, Protomaps, GeoNames, terrain) behind the (i) button; touching or
  moving the map closes them. The tilt applied when turning on Terrain or 3D
  buildings (`maps.tilt_3d`, 45°) and the maximum manual tilt (`maps.max_pitch`,
  up to 85°) are set in Configuration.
- **House numbers**: the **Nos.** button shows house numbers (from zoom 16,
  highlighted and always visible).
- **Points of interest**: with the **Points of interest** button (off when the
  map opens), from zoom 15 a pin per category (restaurants, bars, hotels,
  museums, churches, schools, hospitals, pharmacies, shops, parks, stations,
  car parks…) with the name, which also appears on mouse hover; a click opens a
  box with the type and "Search the web", which searches for the name and the
  municipality ("Pantheon Roma"). Benches, trees, crossings and other unnamed
  street furniture are not shown.
- **MapLibre GL JS** 5.24.1 and the Noto Sans fonts, downloaded once.
- Labels in the interface language (`name:it`, `name:en`…) falling back to the
  local name. The browser must have WebGL enabled.

Download with `scandaglio maps` or by saving the package selection in the
administration: new packages are added, those no longer chosen are removed,
places are redone. `scandaglio maps --redownload` (or the "Download the existing
packages again too" checkbox) also fetches the existing packages again from the
latest build; each new archive replaces the old one only when its download has
finished.

**Place panel in the results.** Searching for the exact name of a city, an
area, a lake or a mountain in the downloaded packages, a small map with a
marker appears to the right of the results, with the type of place, the
population and the weather (now, minimum and maximum, wind and the next three
days); a click opens the Maps tab. On phones the panel comes before the
results. The weather (`maps.weather`) comes from Open-Meteo (CC BY 4.0): our
server requests it from `/weather` with only the coordinates of the place and
keeps it for 30 minutes; the browser contacts no one.
Attributions, shown on the map: © OpenStreetMap contributors (ODbL),
Protomaps, GeoNames (CC BY 4.0), © ESA WorldCover project / Contains modified
Copernicus Sentinel data (2021) for the satellite imagery; MapLibre is under the
BSD-3-Clause license.

**Names in the interface languages.** Points of interest can also be found by
their translated OpenStreetMap name (`name:en`, `name:de`…: "colosseum" finds
the Colosseo) and are shown in the active language; address streets take the
translated names written in the address (`addr:street:de`) or those of the
street with the same name within about 1 km (so Cagliari's "Via Roma" does not
become "Romstraße" because of Bolzano); the municipality is shown with the
GeoNames names (Bolzano → Bozen). This needs addresses rebuilt with this version
(`scandaglio maps addresses --redownload`); old archives keep working with the
local name only.

The same goes for OpenStreetMap **points of interest**: with "bar vittoria
nocera inferiore", "farmacia siniscola" (a pharmacy in Siniscola) or
"distributore esso la caletta" the panel shows the point on the map, the
category, the municipality and how many others there are; a click opens the
Maps tab centred there. To avoid showing up out of place, a point-of-interest
panel appears only if the query has several words and all of them are found (in
the point or in the place), or, with a single word, if it is exactly the name of
a point in a real category (no "Amazon" parcel lockers when searching for
"amazon"). GeoNames monuments and sites with the exact name ("pantheon",
"colosseo") get the panel like cities. The same panel is also the first source
of the **AI overview** (name, category, municipality, coordinates and similar
points nearby, cited as "Maps · OpenStreetMap" with the link to the map): so for
"bar vittoria nocera inferiore" the answer says where the bar is even if no web
page in the index mentions it.

## Running with Docker

All you need is Docker (with Compose v2): the image builds Scandaglio itself.

```bash
mkdir -p dist                 # configuration and data (must belong to you, not root)
cp .env.example .env          # optional: ports, address, extra parts
docker compose up -d          # the first time it builds the image (a few minutes)
docker compose exec admin /opt/scandaglio/entrypoint.sh password   # administration password
```

- **Search** on <http://localhost:8077>, **administration** on
  <http://127.0.0.1:8078> (only from this machine; until the password is set it
  shows how to set it).
- **Configuration and data** live in `./dist`: on first start `scandaglio.toml`,
  `seeds.txt` and `scandaglio.docker.toml` are created (the containers'
  configuration, made by `docker/prepara.py`); changes made from the
  administration go into the latter.
- **First steps**, from the administration ("Crawl and index") or from the
  command line: `docker compose exec admin /opt/scandaglio/entrypoint.sh model`
  (semantic models), then "Start crawl" with "Then rebuild the index". Until
  there is an index, search answers with zero pages.
- The containers run as user 1000 (`UID`/`GID` in `.env` to change it), like
  the files in `dist/`.

**Optional parts**, added with `-f` or once and for all with `COMPOSE_FILE` in
`.env` (files separated by `:`):

| File | What it adds |
|---|---|
| `docker-compose.ollama.yml` | Ollama with the local model for the AI overview (`OLLAMA_MODEL`, default `qwen3:4b-instruct`, downloaded on first start), on the CPU |
| `docker-compose.gpu.yml` | NVIDIA graphics card for vectors (requires the NVIDIA Container Toolkit). Vectors on the card use `scandaglio-cuda`: build it on the host with `./dist.sh` (CUDA Toolkit) and use `SCANDAGLIO_DOCKERFILE=docker/Dockerfile.cuda` with `SCANDAGLIO_BIN=./scandaglio` (the executables in `dist/`); with the standard image the CPU is used |
| `docker-compose.ollama-gpu.yml` | graphics card for Ollama too, together with `docker-compose.ollama.yml` |
| `docker-compose.traefik.yml` | behind an already installed Traefik (external network `web`, certificates from the file provider): search on `https://$SCANDAGLIO_HOST`, administration on `/admin` only from the networks in `SCANDAGLIO_ADMIN_ALLOW`; ports are no longer published and the searcher's IP comes from X-Forwarded-For |

For example, everything together:

```bash
COMPOSE_FILE=docker-compose.yml:docker-compose.ollama.yml:docker-compose.gpu.yml:docker-compose.ollama-gpu.yml:docker-compose.traefik.yml
```

Do not run the container's administration and one started by hand on the same
data directory at the same time: stop one before starting the other.

## The public-facing site

The public server also serves the tab icon (`/favicon.svg`, the logo;
`/favicon.ico` redirects there), `/robots.txt` and `/sitemap.xml`. The sitemap
lists only the fixed pages (home, help, advanced search, statistics, settings,
and maps and AI Mode if enabled) with the address the site was reached at
(scheme from the proxy, `X-Forwarded-Proto`). robots.txt keeps results, APIs,
thumbnails, map jobs and the offline copies of Kiwix packages out of other
search engines (they are infinite or duplicates of the original pages).

## MCP server

`scandaglio mcp` is an MCP (Model Context Protocol) server on stdin/stdout:
Claude Code, Claude Desktop and other MCP clients start it and use it as a
tool. In Claude Code:

```bash
claude mcp add scandaglio -- /path/to/dist/scandaglio mcp
```

| Tool | What it does |
|---|---|
| `search` | search with the operators of the web page; title, URL, snippet, language, date |
| `get_page` | text of a page in the index (up to `mcp.page_chars` characters) |
| `index_stats` | pages, sites, languages, vectors, last build |
| `similar_sites` | sites whose topic is closest to the one given |
| `list_weights`, `set_weight`, `delete_weight` | site weights |
| `list_suggestions`, `add_suggestion` | suggestions (added already approved) |
| `get_config`, `set_config` | options in `scandaglio.toml`, checked as on the Configuration page; keys are not shown |
| `start_job`, `job_status` | starting jobs (crawl, refresh, index, new pages only, vectors, quality scores, import) and their status |

The configuration tools are available only with `mcp.allow_admin = true`.

## Multilingual interfaces

Public search and administration are in Italian, English, French, German,
Spanish and Portuguese. The language is the one chosen in Settings (or in the
selector at the bottom of the administration sidebar), otherwise the browser's,
otherwise `ui.lang`. The texts live in `src/i18n/<lingua>/*.toml`;
`scandaglio langs` copies them into `lang/` next to the configuration, where
they can be corrected or a new language can be added (missing keys stay in
Italian). The AI overview also answers in the interface language.

## AI overview and AI Mode

With `ai.enabled` the search shows the **AI overview** at the top: the model
(Claude, or a local OpenAI-compatible model such as the Ollama one in
`docker-compose.yml`) summarises the top results, citing them, and follow-up
questions can be asked below. The **AI Mode** tab (`/ai-mode`, the first of
the tabs) is the same thing on a full page, as a conversation: each question
searches the index and the answer cites the pages; for follow-up questions the
sources must contain both the topic of the first question and a word from the
new one ("qual è il più famoso?", "which is the most famous?", after "cosa sono
i nuraghi", "what are nuraghi", searches for famous nuraghi). The conversation
stays in the browser tab until "New conversation" is pressed. The same limit of
answers per minute applies (`ai.max_per_minute`).

## Search

Operators, as on Google:

| Query | Effect |
|---|---|
| `black cat` | all the words |
| `"black cat"` | exact phrase |
| `cat OR dog` | at least one of the words (also `\|`) |
| `cat -dog` | excludes a word |
| `intitle:cat`, `allintitle: black cat` | in the title |
| `inurl:wiki`, `allinurl:` | in the URL |
| `intext:cat`, `allintext:` | in the text |
| `cat site:wikipedia.org` | one site only, subdomains included |
| `cat -site:example.com` | excludes a site |
| `cat lang:it` | one language only |
| `cat after:2024-01-01`, `before:2025` | by publication date |
| `"the * of rome"` | phrase with any word in place of `*` |
| `olympics 2020..2024` | any of the numbers in the range |
| `define:entropy` | the sentence that defines the word |
| `report filetype:pdf` | one document type only |

On the results page: Tools (period, language, verbatim, ranking profile), Refine
(languages and sites), ⋮ menu (cached copy, similar pages, same site), related
searches, "Did you mean", autocomplete, synonyms, SafeSearch, sitelinks,
"People also ask", knowledge panel, schema.org rich results, instant answers
(calculations, conversions, time in cities), Images, News and Videos tabs,
**similar sites** (⋮ menu: sites with the closest topic, from the average
semantic vectors of their pages) and **`!bang` shortcuts** (`!w roma` opens the
search on Wikipedia, `!gh rust` on GitHub; list on the administration's
Shortcuts page). The same page translated into several languages appears only
once, in the searcher's language (`search.collapse_translations`).

**AI overview** (section `[ai]`, off by default): at the top of the results,
streamed, with lists, citations as labels with the site name and the sources
alongside (once the answer is complete, the cited ones remain). "Show more",
copy, vote (`data/ai-voti.jsonl`: question, vote, time, model and cited sources,
no addresses or cookies) and "Ask anything" to continue the conversation:
follow-up questions look for new sources together with the context of the
first one, and if they are generic ("tell me more") they reuse the initial
sources. Claude via the Anthropic API, with automatic fallback, or any model
with an OpenAI-compatible API, including local ones. When on, it sends the
question and the texts of the top results to the chosen provider.

**Votes on the AI overview** (administration, Evaluation): how many "useful" and
"not useful" in total and in the last 30 days, by model, and the latest answers
judged not useful with their cited sources, to tell whether the search or the
model was wrong. "Add to evaluation" opens a new search of the test set already
filled in with that question: by giving the expected results, the fix can be
measured with `scandaglio evaluate`. Votes do not change the answers by
themselves.

**Semantic search.** With the local multilingual-e5-small model every page has a
meaning vector: results are reordered taking it into account, and if no page
contains the words searched for, related pages appear.

**Reranker** (section `[rerank]`, off by default). After the search, a
multilingual cross-encoder model
([cross-encoder/mmarco-mMiniLMv2-L12-H384-v1](https://huggingface.co/cross-encoder/mmarco-mMiniLMv2-L12-H384-v1),
Apache-2.0 license, about 470 MB, `scandaglio model reranker`) reads the query
together with each of the top `top_n` results (title and beginning of the text,
`passage_tokens` tokens) and gives each one a relevance judgement. The judgement
(scaled between 0 and 1) is blended with the position the result had, with
weight `weight`: pages the model finds truly relevant move up, those it judges
unrelated move down, and when it is unsure the order stays almost as before.
The model is loaded only once, on first use (or at server start), on the
graphics card if `[gpu]` allows it, otherwise on the CPU. The computation
proceeds in batches of `batch` results on a separate thread, for at most
`budget_ms` milliseconds: if time runs out only the batches already scored are
reordered, and if the model is missing, busy with `max_parallel` searches or
not responding, the results come out in the previous order. On the CPU it costs
about one second per search with the default values (30 results, 64-token
passages): that is why it is off; with 20 results the time drops by a third.
`RUST_LOG=scandaglio=trace` shows the model's judgement on each result. Other
XLM-RoBERTa models (for example `BAAI/bge-reranker-base` or
`BAAI/bge-reranker-v2-m3`, larger and suited to a graphics card) are chosen with
`rerank.model`, downloaded with the same command and take effect on restart.

**Images searched by content** (section `[images]`, off by default).
The Images tab usually finds images whose alt text or caption contains the
words searched for. With this feature it also finds those that *show* what you
are looking for: "tramonto sul mare" finds photos of sunsets even without any
text, and the same goes for "sunset over the sea", "coucher de soleil sur la
mer" or "Sonnenuntergang am Meer", because the model is multilingual. An
image–text model turns every image and every query into a vector in the same
space; an image and a text that resemble each other have nearby vectors.

- *Model*: [SigLIP 2](https://huggingface.co/google/siglip2-base-patch16-256)
  by Google (`google/siglip2-base-patch16-256`, Apache-2.0 license, about 1.5 GB:
  vision part 93 million parameters, text part 282 million, 768-number
  vectors), run locally with candle, on the CPU or on the graphics card
  (`scandaglio-cuda` variant, like the semantic vectors). It is downloaded from
  Hugging Face with `scandaglio model images` into `data/models/` (resumed
  if interrupted, sizes and SHA-256 hashes checked); the weights are not in the
  repository. Reference: M. Tschannen et al., "SigLIP 2: Multilingual
  Vision-Language Encoders with Improved Semantic Understanding, Localization,
  and Dense Features", 2025. Alternatively `images.model` accepts other models
  of the same family: `google/siglip2-base-patch16-224` (224-pixel images,
  about a quarter faster) or `google/siglip-base-patch16-256-multilingual` (the
  first multilingual version, Apache-2.0); changing it recomputes all vectors.
- *Computation* (`scandaglio images`, from the administration "Compute vectors
  of new images" in "Crawl and index", or scheduled with `schedule.images_at`):
  for the images of indexed pages and their preview (`og:image`) it downloads
  those that do not have a vector yet, with the crawler's User-Agent, respecting
  robots.txt, one at a time per site with a pause of `images.delay_ms`
  (`images.concurrency` sites at once), at most `images.max_kb` per image; it
  skips SVGs, icons and images smaller than `images.min_side` pixels. Images
  from Kiwix packages are read from the ZIM file, without network access. At
  most `images.max_per_run` images per run, taken from the sites in turn; the
  others the next time. Vectors already computed are reused, images that cannot
  be read are retried after `images.retry_days` days, progress is saved every
  15 minutes and Ctrl-C (or "Stop") saves what is ready. It runs at low
  priority.
- *Images without a description*: the crawler usually keeps only images with
  alt text or a caption. With `images.enabled` it also keeps the others, in the
  free slots (`crawl.max_images_per_page`): they come in from pages fetched or
  rechecked after it is turned on (`scandaglio refresh`, "Refetch the site"),
  then `scandaglio index` and `scandaglio images`.
- *Search*: the query becomes a vector with the text part of the model (on
  another thread, while the text search runs; the last 512 queries stay in
  memory), it is compared with all the image vectors (in parallel: about 35 ms
  with 200,000 images; beyond a few million an approximate index such as HNSW
  would be needed) and the `images.candidates` closest ones above the
  `images.min_logit` threshold are kept (on the model's scale, so it also
  applies to the other SigLIP models). Only those from pages that pass the same
  filters as the search remain: SafeSearch, language, `site:` and `-site:`,
  dates, ranking profile, excluded sites. Then the images found by text and
  those found by content are merged by position (reciprocal rank fusion,
  constant `semantic.fusion_k`, weight `images.weight`): images found both ways
  rise to the top. With "verbatim" only text search is used.
- *Space and time* (measured on this computer, i9-9880H with the CPU already
  busy): about 1.5 KB per image in `data/image_vectors.bin`, the same amount in
  memory in the server, plus about 1.2 GB for the text part of the model. On
  the CPU 0.25–0.5 s per image (0.4 s on average), on the graphics card about
  20 ms with batches of 8–32 images (1.2 GB of card memory); a query vector
  costs 0.1–0.15 s on the CPU. With the roughly 160,000 distinct images of the
  reference index: about 250 MB on disk, 18 hours of computation on the CPU or
  less than 3 on the graphics card, but polite downloading (one image per
  second per site) can take longer when a single site has tens of thousands of
  images.

To turn it on: `images.enabled = true` (administration Configuration or
`scandaglio.toml`), `scandaglio model images`, then `scandaglio images`
(several times if needed, until the images run out). The server uses the
vectors within 5 seconds of each save, without a restart.

**Sites with trackers rank lower.** The crawler counts the third-party trackers
on each page: scripts, images ("pixels"), iframes and stylesheets loaded from
another site, plus the URLs written in inline scripts and in `noscript` blocks
(so the Facebook pixel and Google Tag Manager inserted by code are seen too),
matched against the [EasyPrivacy](https://easylist.to/) list (GPLv3 or
CC BY-SA 3.0 license). `scandaglio lists` downloads it from `crawl.tracker_list`
and keeps only the rules by domain (`||domain^`) or by domain and path
(`||facebook.com/tr?`), about 52,000, in `data/liste/tracker.txt`; rules
restricted to certain sites (`domain=`), regular expressions and cosmetic
filters are discarded. A resource counts only if it is on another site
(different registrable domain: `cdn.example.com` is the same site as
`www.example.com`), and distinct tracking sites are counted: two scripts from
`doubleclick.net` count as one. The archive stores how many there are and which
ones (columns `trackers` and `tracker_hosts` of `pages`, added by themselves on
opening without rewriting the table; -1 = unknown), and the index keeps them in
a fast field. Search multiplies the score by
1 / (1 + `search.tracker_weight` × ln(1 + trackers)): with the default weight of
0.15 a page with one tracker is worth about 91%, with three 83%, with ten 74%;
0 turns the penalty off. Pages whose count is unknown stay as they are: those
imported from Common Crawl (the WET file has only the text) and those archived
before this feature, because the archive keeps the extracted text and not the
HTML, so they cannot be recounted without fetching them again: they are counted
automatically when they are refetched (`refresh` fetches changed pages again,
"Refetch the site" and suggested pages fetch them in any case). The ⋮ menu of
each result says how many trackers the page has, if known. A full index rebuild
(`scandaglio index`) is needed for the field to enter the index: with an older
index search works as before and the penalty has no effect.

**Text quality** (section `[quality]`). Every page gets a score from 0 to 5 on
the value of its content, like the
[FineWeb-Edu](https://huggingface.co/HuggingFaceFW/fineweb-edu-classifier)
classifier does but in all languages: 0 problematic (spam, broken text,
pornography, casinos), 1 no value (menus, login pages, shops without text), 2
minimal, 3 basic, 4 good, 5 excellent. It is mainly useful for Common Crawl
pages, which have no links for PageRank, and complements the usual hand-written
rules (pages that are too short, made of links, error pages), which remain.

- *The model.* There is no second model to run on the texts: the score is a
  linear regression (a "head", 384 weights and an intercept, built into the
  executable in `src/quality/testa.json`) on the multilingual-e5-small vector
  the page already has for semantic search. It is the same recipe as
  FineWeb-Edu (frozen embedding model, head trained on top). The head comes
  from the human judgements of
  [FineWeb-C](https://huggingface.co/datasets/data-is-better-together/fineweb-c)
  (volunteers who rated Common Crawl pages, ODC-By 1.0 license): 19,803 pages
  in the 32 languages with at least 0.2% of the index; rare languages are left
  out because there "problematic" almost always means "wrong language". The
  English FineWeb-Edu classifier is not used: it is English-only (a third of
  the index) and requires a second model on the texts.
- *How accurate it is.* On a never-seen test set (511 pages rated by three
  people, [JQL](https://huggingface.co/datasets/JQL-AI/JQL-Human-Edu-Annotations),
  ODC-By, with translations into the other languages) the order of the scores
  resembles the human one with a Spearman correlation of 0.63 in English (which
  is not in the training data), 0.65–0.68 in German, Spanish, French, Italian,
  Portuguese, Dutch and Polish, 0.63 in Chinese. This means: it separates spam,
  pornography, empty or utility pages well from articles and informative pages,
  but between two decent pages it is often wrong. Russian and Japanese are not
  in JQL: on the tenth of FineWeb-C held out (single-person judgements, noisier)
  they are at 0.54 and 0.53, like Italian (0.51) and Spanish (0.47). The text
  read is the same as for the vector (title and first 128 tokens): a page that
  starts with a long menu looks worse than it is.
- *Different languages.* The head does not give the same score to the same page
  written in different languages (on the JQL translations the average ranges
  from 1.5 for Ukrainian and 1.65 for English to 2.4 for Chinese), and in the
  index the typical page scores 1.1 in English and Spanish, 1.5 in Italian, 1.7
  in German. That is why, in ranking, each page is compared with the typical
  page (the median) of its language, computed by the engine at startup for
  languages with at least `quality.per_language_min` pages (1000); the others
  use the median of the whole index.
- *In ranking.* The score is multiplied by ((1 + score) / (1 + language
  median)) raised to `search.quality_weight` (0 = off): with 0.4 an English page
  scoring 0 would be worth about 75%, one scoring 2.5 about 123%. **It is off on
  purpose**: on the test set (6 December 2026) every weight makes the order
  worse, both in searches for a specific site and in informational ones
  (nDCG@10: 0.766 off, 0.740 with 0.2, 0.696 with 0.4, 0.628 with 0.7; for
  informational searches from 0.902 to 0.827 with 0.4). Home pages and short
  but correct pages get low scores. It remains available for ranking profiles
  (for example `weights = "search.quality_weight=0.3"`). The factor is applied
  to the keyword score and again after the fusion with semantic search, which
  looks only at positions and would otherwise cancel it (and let through login
  pages that semantic search finds "related" to everything). The weight is
  gentle on purpose: it moves results by a few positions, it does not overturn
  relevance. Pages without a score (without a vector) stay as they are.
- *Computation and files.* The scores live in `data/quality.bin` (id and score
  in one byte, about 9 bytes per page), next to `vectors.bin`: no index rebuild,
  and without the file search works as before. They are redone automatically at
  the end of every `scandaglio vectors` (and at each of its intermediate saves),
  or with `scandaglio quality` or from the "Text quality" box in "Crawl and
  index": everything is redone each time, because for 938,000 pages a couple of
  seconds are enough (reading `vectors.bin` costs more than the computation).
  The expensive part is the vectors, already computed separately and only for
  new or changed pages: 13–20 per second on the CPU (about 14 hours the first
  time for a million pages), 150–250 per second on the Quadro RTX 3000 (about an
  hour and a quarter). The public server reloads the file within 5 seconds.
- *Retraining the head.* `python3 -I tools/esempi_qualita.py addestramento
  esempi.jsonl` downloads the examples (about 40 minutes, with pauses for the
  Hugging Face rate limit), `prova prova.jsonl` the JQL set; then
  `scandaglio quality --train esempi.jsonl --test prova.jsonl` computes the
  vectors of the examples (on the graphics card if `[gpu]` allows it; the first
  time a couple of minutes on the card, half an hour or more on the CPU, then
  they stay in `esempi.jsonl.vettori`), chooses the regularisation on a tenth of
  the examples held out, prints the measurements language by language and
  writes the head to `data/models/qualita.json`;
  `quality.head = "models/qualita.json"` uses it instead of the built-in one.
  The example format is one JSON line per page with `text`, `score` (0–5) and
  `lang`: you can train on your own judgements.

The Overview shows how many pages have a score, the median, the pages per band
and the typical page of the main languages; `scandaglio search` prints the
score of each result and the API returns it in the `quality` field.

API: `/api/search?q=…` (parameters `p`, `t`, `lr`, `v`, `pr`), `/suggest?q=…`.

## Ranking profiles

A profile is a set of saved rules that searchers choose for their search (an
idea taken from Stract's "optics", without its code): from the **Ranking
profile** menu in the results' search tools, with `pr=<chiave>` in the URL
(`pr=-` = none), or as the default in Settings (saved in the cookie like the
other preferences). Those who do not choose use `profiles.default` (empty = no
profile, the usual ranking). A profile applies only to that search, including
the following pages, the other tabs, the AI overview and AI Mode, which look for
sources with the same profile; other searches running at the same time are not
affected.

Each profile combines:

| Rule | Effect |
|---|---|
| `sites`, `exclude_sites` | only these sites / never these sites, subdomains included |
| `langs` | only pages in these languages |
| `filetypes` | only these file types (`html`, `pdf`, `docx`, `odt`…) |
| `kinds`, `exclude_kinds` | page types from schema.org structured data: `video`, `prodotto` (product), `ricetta` (recipe), `evento` (event) (many pages do not declare them) |
| `max_age_days` | only pages published in the last days (only pages with a date count) |
| `paths`, `exclude_paths` | URL words, such as `/blog/` or `/news/sport/` (several words: consecutive). They are matched against the words of the whole URL, site name included: `/blog/` also matches `blog.example.com`; one match is enough |
| `boosts` | weights of sites or site lists: `{ sites = ["a.it", "b.it"], weight = 1.5 }` (above 1 moves up, below 1 moves down; they add to those on the Site weights page) |
| `weights` | changed ranking values, in the evaluation format: `"search.pagerank_weight=0.2 rerank.enabled=true"` |

The values in `weights` can be any of the numbers and yes/no options of the
`[search]`, `[semantic]` and `[rerank]` sections, including those added in the
future, except those in `profiles.locked`, which do not concern ranking
(results per page, batches, threads…); they are checked like the configuration
(same limits). During a search with a profile, the configuration with those
values applies only on that search's thread. `search.freshness_all_tabs`
brings the recent-pages boost of the News tab to all tabs.

Profiles live in `data/profili.toml`: a TOML file because a profile is made of
lists, it reads and edits well by hand and can be copied from one installation
to another, like the evaluation test set. While the file is missing, the example
profiles built into the executable apply (the project's `profili.toml`, with the
format explained at the top); the administration's **Profiles** page writes it
(atomically) and the public server reloads it within a few seconds. The example
profiles, with name and description in the six languages:

| Profile | Rules |
|---|---|
| Recent news (`notizie`) | only pages with a date in the last year; recent-pages boost in all tabs (`news_freshness_boost` 2.5, `news_freshness_days` 14) |
| Blogs and opinion (`blog`) | URL words such as `/blog/`, `blogspot`, `wordpress`, `substack`, `medium`, `/opinioni/`, `/editoriale/`; PageRank less important (0.15), so small blogs come up too |
| Technical documentation (`documentazione`) | URL words such as `/docs/`, `/manual/`, `/reference/`, `/api/`, `/wiki/`, `readthedocs`; MDN, docs.rs, docs.python.org, Microsoft Learn, ArchWiki and other well-known sites ×1.5 |
| Educational content (`educativi`) | Wikipedia and sister projects, Treccani, Britannica, Khan Academy, OpenStax ×1.6; no product pages; PageRank more important (0.5) |
| No shopping (`senza-commercio`) | no product pages, about thirty large online shops (Amazon, eBay, AliExpress, Temu, Zalando, Subito, price comparison sites…) and URLs with words such as `/shop/`, `/cart/`, `/carrello/`, `/prodotto/`, `/offerte/`. It is an approximation: some shops get through, some useful pages disappear |

URL words and page types are heuristics: they recognise many pages but not all.
With a filtering profile, related pages found by semantic search without the
searched words go through the filters too.

From the command line: `scandaglio search --profile notizie elezioni sardegna`
and `scandaglio evaluate --profile blog` (every configuration with that profile;
the run name records it). The Profiles page has the same "Evaluate with the
test set" button.

## Ranking evaluation

A test set of about a hundred searches, each with its expected results and
their grade, measures whether a ranking change (weights, semantics, reranker,
profiles) improves or worsens the results. It is used before and after every
change and to decide whether to turn on the reranker.

**The test searches** live in `data/valutazione.toml`; if the file is missing,
the one built into the executable is used (the project's `valutazione.toml`),
copied into the data directory on the first run. It can be edited by hand or
from the administration's Evaluation page, which rewrites it atomically
(temporary file and then rename, like the configuration). Each search has the
text, the searcher's language (used as the interface language in the test
search), the type (`nav`: looking for a specific site; `info`: looking for
information), notes and the expected results:

```toml
[[query]]
text = "la nuova sardegna"
lang = "it"
kind = "nav"
expected = [
  { url = "https://www.lanuovasardegna.it/", grade = 3 },  # one specific page
  { host = "lanuovasardegna.it", grade = 2 },             # the whole site, subdomains included
]                                                         # also { prefix = "https://…/", grade = 1 }
```

The grade goes from 1 (useful) to 3 (the right answer). When comparing URLs,
http or https, "www.", the trailing slash, the fragment (`#…`) and characters
written as `%C3%A0` do not matter. Each expected result counts only once: the
first result that matches it takes its grade (two pages from the same expected
site do not count twice). A search without expected results says that the index
has no good answer (written in the notes): it does not enter the averages, but
the summary shows what the engine returns, to check that it does not make one
up. The starting set has 115 searches suited to this index (official sites,
Sardinian and Italian news, technical documentation, pages in English, French,
German, Spanish, Portuguese, Polish, Russian, Japanese and Chinese, a few
paraphrases that do not use the words of the title), with 180 expected results
checked one by one against the index; 9 have no good answer.

**The measures**, per search and on average, range from 0 to 1 (higher is
better) and look at the top 10 results, like the first page:

| Measure | What it says |
|---|---|
| nDCG@10 | how close the order of the top 10 results is to the ideal one. Each expected result is worth 2^grade − 1 (1, 3 or 7) divided by the base-2 logarithm of its position plus one: at the top it is worth everything, in second place 63%, in tenth place 29%. The sum is divided by that of the perfect order (the expected results in a row, highest grade first) |
| MRR | the reciprocal of the position of the first useful result: 1 if it is first, 0.5 if second, 0.33 if third, 0 if there is none in the top 10 |
| P@5 | the share of the top 5 results that are expected (with a single right answer the maximum is 0.2) |
| Recall@10 | the share of the expected results that appear in the top 10 |

**The command** `scandaglio evaluate` passes each search to the engine like the
public server does (site weights, SafeSearch, semantics and reranker according
to the configuration), once for each configuration to compare, and prints
averages, the nDCG of each search with the differences, the 5 best and the 5
worst, the searches without an answer and the expected results that are no
longer in the index. The index is opened read-only. The configurations are
those in `eval.variants`, or those given with `--variant` (repeatable), in the
form `"name: section.key=value …"`: `base` is the configuration in use as it is,
the others change only the values given.

```bash
scandaglio evaluate                                       # the configurations in eval.variants
scandaglio evaluate --variant base --variant "r05: rerank.enabled=true rerank.weight=0.5"
scandaglio evaluate --only cagliari --no-save       # only some searches, without saving
scandaglio evaluate --check                            # are the expected results in the index?
scandaglio evaluate --profile notizie                     # with a ranking profile
```

Each run is saved in `data/valutazione/YYYYMMDD-HHMMSS.json` (date, pages in
the index, and for each configuration the changed values, the averages and, for
each search, measures, time and top 10 results with the grade obtained);
`eval.keep_runs` of them are kept. The reranker uses a single model per run:
variants with different `rerank.model` values must be tried in separate runs.
It is best to give the reranker a generous `budget_ms` (as in the default
variant) so as to measure its quality and not the CPU timings of the moment.

**The administration's Evaluation page** shows the averages of the latest runs,
a search-by-search comparison between two configurations chosen in menus A and
B (even from the same run: for example base and reranker), from the most
worsened to the most improved, the form to add, edit or remove searches and
expected results, and the button to start a run. The run executes as a job in
the background lane of "Crawl and index": it reads the index without writing
it, so it does not have to wait for or stop crawls, imports and indexing in the
main lane, which take hours; the background lane hosts vectors and maps and is
almost always free.

**First measurement** (6 December 2026, 938,415 pages, 106 searches with
expected results; reranker with the default `[rerank]` values and a generous
maximum time):

| Configuration | nDCG@10 | MRR | P@5 | Recall@10 | ms per search |
|---|---|---|---|---|---|
| base (semantics on, reranker off) | 0.766 | 0.873 | 0.249 | 0.821 | 190–360 |
| without semantics | 0.733 | 0.857 | 0.238 | 0.784 | 30–60 |
| reranker, weight 0.7 (default) | 0.758 | 0.872 | 0.242 | 0.818 | 830–3,100 |
| reranker, weight 0.5 | 0.759 | 0.884 | 0.245 | 0.804 | 2,900 |
| reranker, weight 0.3 | 0.765 | 0.883 | 0.247 | 0.809 | 1,900 |
| reranker, 128-token passages | 0.759 | 0.870 | 0.247 | 0.813 | 2,200 |

Times depend on the CPU load at that moment. Semantics helps above all with
informational searches (nDCG 0.902 versus 0.849) and paraphrases; specific
sites remain the weak point (nDCG 0.641: "der spiegel", "el mundo periódico",
"le monde", "united nations" do not find the site's home page, even though it
is in the index). The reranker improves some searches (unione sarda, raiplay,
bbc news, claude api) but worsens just as many, especially navigational ones
(mozilla, sqlite, trenitalia, faz: it prefers inner pages to the home page):
with these weights it is not worth the extra second per search and stays off.

## How it works

```
seeds.txt, suggested ─► crawl ─┐
Common Crawl (WET) ──► importa ─┴► data/crawl.db ─► index ─► data/index ─► serve
                                                    vettori ─► data/vectors.bin ─┤
                                                    qualita ─► data/quality.bin ─┘
```

| Module | Role |
|---|---|
| `crawl/` | loop, resume and suggested sites, scheduler with per-language quotas, robots.txt, requests with retries, discard reasons (`reasons`), feeds, sitemaps, refresh |
| `import/` | Common Crawl WET files: streaming reading, downloading, per-language quota |
| `parse/` | text, dates, charset, schema.org, images, feeds, resources loaded by the page, PDF/DOCX/ODT |
| `text/` | per-language analyzers, simhash, language codes and names, language detection (`langid`: fastText lid.176 or whatlang) |
| `trackers/` | EasyPrivacy list reduced to domains, resource matching, per-page count, ranking factor |
| `index/` | lightweight catalogue, PageRank, near-duplicates, writing in blocks |
| `search/` | operators, ranking, site weights on candidates, semantics, reranker, translated duplicates, results page |
| `eval/` | ranking evaluation: test searches, URL comparison, measures, configurations to compare, saved runs |
| `semantic/` | models (vectors and the reranker's cross-encoder), downloading, low-priority vector computation with periodic saves |
| `vision/` | images searched by content: SigLIP model (vision and text parts), downloading with hash checks, the `images` job (polite downloading, decoding, vectors), the half-precision `image_vectors.bin` store, fusion by position |
| `quality/` | text quality classifier: linear head on the vectors, scores in quality.bin, training, ranking factor |
| `ai/` | prompts, Anthropic and OpenAI streaming, safe Markdown |
| `web/` | public server: pages, AI overview, cache, per-IP limit, HTTPS |
| `admin/` | administration: one page per file |
| `config/` | sections, values from the example file, the Configuration page form |
| `i18n/` | language catalogues and language selection |
| `store.rs`, `settings.rs` | the crawler's SQLite archive; weights and suggestions |
| `pagetext.rs` | page text read from the archive read-only, in groups, for snippets, cached copy, sources and vectors |

**Recent pages first.** With `crawl.prefer_recent` sitemaps are read starting
from the most recent (news sitemaps first, then by `lastmod`) and their URLs
from the newest; in a site's queue, pages with a date (in the URL,
`/2024/05/31/`, or from the sitemap and feeds) go ahead of older ones.
`crawl.max_age_days` discards pages older than N days (0 = no limit).

**Renewal of full sites.** A site that already has `max_per_host` pages takes no
new ones; with `crawl.prefer_recent` and `crawl.renew_full_sites` (on by
default), however, a more recent page can replace an old one. The rules:

- *admission:* a page enters a full site only if it has a date known before
  fetching it (sitemap `lastmod`, feed entry date or date in the URL) and that
  date is newer, by at least `crawl.renew_min_gap_days` days, than the oldest
  dated page of the site. Once the page is fetched, the publication date it
  declares applies, if present: if that is no longer enough, the page is not
  archived (reason "page limit reached"). Pages without a date do not enter;
- *replacement:* once the new page is archived, the oldest page of the site
  among those with a date (declared publication date, otherwise the date in the
  URL; on a tie, the one discovered first) leaves the archive. Pages without a
  date (home pages, sections, evergreen pages) never leave. The site stays at
  `max_per_host` pages; the removed pages appear in Cleanup with the reason
  "replaced by a newer one" and disappear from the index at the next
  `index --new`;
- *budget:* each crawl attempts at most `crawl.renew_per_host` replacements per
  site, newest first, with the usual rules (robots.txt, `noindex`, minimum text,
  pause between requests). Candidates come from the links of visited pages, from
  sitemaps and from feeds (including those read by `refresh`); when a crawl
  resumes, URLs of full sites still in the queue also go through renewal.

A replacement does not make the archive grow, but it counts towards
`max_pages` like any other visit: once the limit is reached, the crawl visits
only suggested sites, so only those are renewed.

**Feeds of suggested sites.** With `crawl.suggested_feeds` (on by default), on
the first visit to a suggested site, after robots.txt and sitemaps, the crawler
reads the home page (if robots.txt allows it) and takes the declared feeds from
it (`<link rel="alternate">` RSS or Atom on the same site); if there are none it
tries the paths in `crawl.feed_paths` (`/feed`, `/rss`, `/feed.xml`…). It reads
at most `crawl.feed_max_per_site` feeds and `crawl.feed_max_items` entries per
feed, one request at a time with the site's pause. The entries, newest first,
join the queue right after the suggested page; on a full site they go through
renewal. The feeds found stay in the archive and `refresh` rereads them.

**Page language.** The language of each page and document (for the crawl's
per-language quotas, the `lang:` filter, translated duplicates, quality medians)
is detected from the title and the beginning of the text with the
[fastText `lid.176`](https://fasttext.cc/docs/en/language-identification.html)
model (176 languages, quantized file `lid.176.ftz` of about 1 MB, read in pure
Rust by the `fasttext-pure-rs` library, without C++). The model is not in the
code: `scandaglio model language` downloads it into `data/models/lid.176/`
(with resume, checking its size and SHA-256); with
`crawl.lang_model = "fasttext"` crawl, refresh and Kiwix download it by
themselves if it is missing. With `"auto"` (the default) it is used if present,
otherwise it falls back to
[whatlang](https://github.com/greyblake/whatlang-rs), with a single message in
the log; `"whatlang"` excludes it. If the
probability of fastText's answer is below `crawl.lang_min_prob` (0.5), the
language declared by the page (the `lang` attribute of `<html>`) wins, if
present. Pages already in the archive keep their previous language until they
are refetched. On a test sample of 171 sentences in 12 languages (it, en, fr,
de, es, pt and six others), the 147 short ones (up to 60 characters, like titles
and menu items) are recognised 96% of the time by lid.176 against 80% for
whatlang (which often confuses Spanish and Portuguese, or takes "About us" for
French); long texts 100% by both. It costs no more: about 0.15 ms per page on
one core (fastText reads the first 2000 characters; whatlang on its 5000 about
0.2 ms), less than 3 MB of memory and 10 ms to load it. The lid.176 model is by
Facebook AI Research, distributed under the
[CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/) license
(A. Joulin, E. Grave, P. Bojanowski, T. Mikolov, *Bag of Tricks for Efficient
Text Classification*, 2016).

## Crawler etiquette

It identifies itself with `crawl.user_agent` (default `ScandaglioBot/1.0`),
respects `robots.txt` (including `Crawl-delay`, up to
`crawl.max_crawl_delay_secs`), `noindex`/`nofollow` and `rel=nofollow` links,
makes only one request at a time per site with a pause of at least
`crawl.delay_ms`, and downloads at most `crawl.max_page_kb` per page. The feed
discovery for suggested sites and the replacements on full sites also go
through robots.txt and the same pause. The `images` job downloads images with
the same User-Agent, respects robots.txt (and its `Crawl-delay`), one at a time
per site with a pause of at least `images.delay_ms`, at most `images.max_kb` per
image.

## Next steps

Ideas for future development, with priority and effort estimates, are in
[ROADMAP.md](ROADMAP.md).

## License

Copyright © 2026 Antonio Sanna and contributors.

Scandaglio is free software: you can redistribute it and/or modify it under the
terms of the [GNU Affero General Public License](LICENSE) as published by the
Free Software Foundation, either version 3 or (at your option) any later version
(`SPDX-License-Identifier: AGPL-3.0-or-later`, at the top of every source file).
It is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY;
see the license text for details.

**If you offer it over a network.** Section 13 of the AGPL requires offering the
source code to those who use the service over a network. Scandaglio does this
by itself: at the bottom of every page there is the "Source code" link, which
leads to `server.source_url` (the address of your own repository, to be set in
Configuration if you modify the program) or, if empty, to the `/license` page
with the license and the full text (`/license.txt`). The note at the bottom of
the home page (`ui.home_notice`, one line per language: "it: …", "en: …", and a
line without a code for the others) and the copyright line (`ui.copyright`) are
set in Configuration.

**Third-party data, models and libraries.** They remain under their own
licenses (OpenStreetMap ODbL, GeoNames, ESA WorldCover and AGEA CC BY 4.0, Kiwix
content according to the original projects, downloaded models under their own
licenses, Rust libraries MIT, Apache-2.0, BSD and similar): the list is in
[THIRD-PARTY.md](THIRD-PARTY.md). The repository contains no data or models,
apart from the small head of the quality classifier (trained on FineWeb-C,
ODC-By 1.0): they are downloaded on use, from the original sources.

**Contributing.** See [CONTRIBUTING.md](CONTRIBUTING.md); for vulnerabilities
[SECURITY.md](SECURITY.md).

## Troubleshooting

- **A suggested site does not get in.** Check the reason on the Suggestions
  page. Many WordPress sites have the "Discourage search engines from indexing
  this site" option turned on (Settings → Reading), which puts `noindex` on
  every page: Scandaglio respects it, as Google does.
- **"The site does not respond".** The crawler cannot connect: server down,
  firewall or routing. It stays in the queue and is retried at the next crawl.
- **Bursts of DNS errors.** The crawler retries robots.txt and pages up to 3
  times with increasing pauses; if they continue, reduce `crawl.concurrency`.
- **The AI overview does not appear.** Check `ai.enabled` and the key
  (administration, Configuration); errors are in the server log, never with the
  key.
