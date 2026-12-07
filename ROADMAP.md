# Next steps

Ideas collected for Scandaglio, in rough order of priority. Each item says what
it does, why it is useful and a rough estimate of the work it takes. Ideas taken
from other projects (for example Stract, AGPL-3.0) are ideas only: no code was
copied.

## Ranking and results

1. ✅ **Ranking profiles** (done, inspired by Stract's "optics"). Rules saved in
   `data/profili.toml` and chosen by the searcher («Profile» menu in the search
   tools, `pr=` in the address, default in the settings or in
   `profiles.default`): filters (sites, languages, file and page types, age,
   words in the address), site weights and ranking values changed in the same
   form as the evaluation (PageRank, freshness, semantics, reranker, and any
   future option such as quality). Five example profiles (recent news, blogs,
   documentation, educational content, no commerce), a Profiles page in the
   administration with preview and evaluation. *Work: medium.*
2. ✅ **Sites with trackers ranked lower** (done). The crawler counts the
   third-party tracking scripts and pixels on each page (EasyPrivacy list,
   downloaded with `scandaglio liste` like the SafeSearch list); ranking pushes
   down the pages that have them with the weight `search.tracker_weight`, and
   the ⋮ menu of the results and the Overview show the counts. *Work: medium.*
3. ✅ **Similar sites** (done). For each site, an average vector of its pages
   (from the semantic vectors already computed); «Similar sites» in the ⋮ menu
   of the results and in the administration. *Work: small.*
4. ✅ **`!bang` shortcuts** (done). `!w roma` opens Wikipedia, `!gh scandaglio`
   GitHub and so on; the list can be edited from the administration.
   *Work: small.*
5. ✅ **Multilingual reranker** (done). A cross-encoder model
   (mmarco-mMiniLMv2-L12-H384-v1) reads query and page together for the top 30
   results and reorders them, blending its judgement with the previous order
   (`[rerank]` section, off by default because on the CPU it costs about one
   second per search). *Work: medium.*
6. ✅ **Text quality classifier** (done). A linear head on the
   multilingual-e5-small semantic vectors already computed, trained on the
   human judgements of FineWeb-C (about 90 languages, ODC-By), gives each page a
   score from 0 to 5 for the value of its content, like the FineWeb-Edu
   classifier: a few seconds for the whole index, in `data/quality.bin`
   (`scandaglio qualita`, and automatically after the vectors). Ranking uses it
   with the weight `search.quality_weight`, alongside the hand-written rules;
   also measured on languages other than English. *Work: medium.*
7. ✅ **Test set for ranking** (done). About a hundred searches with their
   expected results and grades (`data/valutazione.toml`), the
   `scandaglio valuta` command, which measures nDCG@10, MRR, P@5 and Recall@10
   comparing several configurations, and the Evaluation page of the
   administration with history, comparisons and editing of the searches (a
   basis for possible *learning to rank*). *Work: medium.*

## Crawler and data

8. ✅ **RSS and Atom feeds of suggested sites read right away** (done) during
   the crawl, to get the latest articles even without a sitemap. *Work: small.*
9. ✅ **Refreshing full sites** (done). A site that already has `max_per_host`
   pages (like lanuovasardegna.it, filled with articles from 2014) takes no new
   ones: replace the oldest pages with the most recent when `prefer_recent` is
   on. *Work: medium.*
10. ✅ **Better language detection** (done). The fastText `lid.176` model
    (about 1 MB, CC BY-SA 3.0, read in pure Rust with `fasttext-pure-rs`),
    downloaded with `scandaglio modello lingua`, detects the language of pages
    and documents; without the model whatlang is used (`crawl.lang_model`,
    threshold `crawl.lang_min_prob`). On short test sentences: 96% against
    whatlang's 80%. *Work: small.*
11. ✅ **Page text stored only once** (done). The index searches the text and
    internal headings without storing them; snippets, cached copy, AI overview
    sources, MCP, reranker and vectors read them from the archive, with one
    query per group of pages. About 2.2 KB less per page (2 GB on a million
    pages) after a full rebuild; search is also faster. *Work: medium.*

## Image search

12. ✅ **Images searched by content** (done). With `[images]` on (off by
    default) the multilingual SigLIP 2 model
    (`google/siglip2-base-patch16-256`, Apache-2.0, about 1.5 GB, run locally
    with candle), downloaded with `scandaglio modello immagini`, turns images
    and searches into vectors in the same space: «sunset over the sea» finds the
    photos even without alt text, in every language. `scandaglio immagini`
    politely downloads the images of indexed pages (robots.txt, pause per site,
    Kiwix images from the ZIM file) and stores the vectors in half precision
    (1.5 KB per image), reusing them; in the Images tab, images found by content
    go through the search filters and are merged by position with those found
    by text. On the CPU about 0.4 s per image, on the GPU about 20 ms.
    *Work: large.*

## Done outside the plan

- ✅ **Local maps** (done): OpenStreetMap vector tiles by package, searchable
  GeoNames places and Geofabrik addresses and points of interest, place card in
  the results and in the AI overview, weather, 3D buildings and terrain (with a
  soft ground shadow), house numbers, layer switcher and controls in the style
  of the best-known maps, a notice of newer maps in the Overview.
- ✅ **Aerial imagery** (done): ESA WorldCover satellite (10 m) and AGEA
  orthophotos (20 cm, CC BY 4.0) prepared by region on a separate machine, with
  zoom-level checks and pruning of satellite tiles that are covered; all of
  Italy covered (zoom 0–17).
- ✅ **Votes on the AI overview** (done): a card in Evaluation with totals,
  votes per model and unhelpful answers that can be turned into test searches.
- ✅ **Kiwix content** (done): Wikipedia and the other Wikimedia projects,
  Stack Exchange (questions only), DevDocs and sites archived with zimit, from
  ZIM files chosen from the catalogue in the administration (language and
  project menus), with verified downloads (SHA-256), outside the crawler's
  limits; «Read offline» (the entry read from the file, only if it is really
  there, explained in How to search), images of the entries in the Images tab
  with thumbnails read from the ZIM file.
- ✅ **Backup and restore** (done): `scandaglio backup` (archive and settings
  with consistent copies, configuration, state files; full mode with index and
  vectors; manifest with SHA-256 fingerprints, rotation, scheduling) and
  `scandaglio ripristina` (verifies, then after confirmation puts the files
  back, setting the previous ones aside); a Backup tab in the administration.
- ✅ **More relevant AI overview** (done): sources led by the encyclopedia entry
  on the topic and by pages in the searcher's language, instructions to start
  from the definition and ignore off-topic sources; measured comparison between
  quantizations of the local model (Q4_K_M kept: Q8_0 almost twice as slow for
  a minimal gain).
- ✅ **Map in the style of the best-known maps** (done): layer switcher,
  compact credits, scale and buttons; the ⋮ menu of the results no longer cut
  off.
- ✅ **Kiwix counts kept separate** (done): in the administration, archive,
  sites, dates, pages per day and trackers count only the crawler's pages, with
  an «offline packages (Kiwix)» bar and the «Offline» column in the site list;
  the home page and the statistics show how many of the indexed pages come from
  the packages.
- ✅ **AI conversation that continues** (done): when switching from the overview
  to AI Mode the answers already written stay (visible and in the context); a
  new question starts a new conversation.
- ✅ **Search stays in the tab** (done): a new search from Images, News or
  Videos stays there instead of going back to All.
- ✅ **Map names in the interface languages** (done): points of interest
  searched and shown with their translated name, translated streets (from the
  address or from the nearby road with the same name), municipalities with
  their GeoNames names.
- ✅ **«Eco» logo, effects and home page look** (done): the sounding lead with
  the sonar echo, tab icon, robots.txt and sitemap.xml; Wave, Particles,
  Searches or Nautical chart effects and a light/dark theme from the
  «Appearance» panel.
- ✅ **Offline mode** (done): set from the administration; only pages from
  downloaded packages, links to the offline copy and consistent figures.
- ✅ **Light home page and shared style** (done): full-screen logo and search
  box, few links at the top and bottom, the same header and footer on every
  page.
- ✅ **Scandaglio bar on offline pages** (done): home, search within the
  package, original page and package index.
- ✅ **More relevant image search** (done): captions with all the words or pages
  on the topic, no fallback to scattered words.
