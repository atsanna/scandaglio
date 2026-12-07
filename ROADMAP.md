# Prossimi passi

Idee raccolte per Scandaglio, in ordine di priorità indicativa. Ogni voce dice
cosa fa, perché serve e quanto lavoro richiede a occhio. Le idee prese da altri
progetti (per esempio Stract, AGPL-3.0) sono solo idee: nessun codice copiato.

## Ordinamento e risultati

1. ✅ **Profili di ordinamento** (fatto, ispirati alle «optics» di Stract). Regole
   salvate in `data/profili.toml` e scelte da chi cerca (menu «Profilo» degli
   strumenti, `pr=` nell'indirizzo, predefinito nelle impostazioni o in
   `profiles.default`): filtri (siti, lingue, tipi di file e di pagina, età,
   parole dell'indirizzo), pesi di siti e valori di ordinamento cambiati nella
   forma della valutazione (PageRank, freschezza, semantica, reranker, e ogni
   opzione futura come la qualità). Cinque profili di esempio (notizie recenti,
   blog, documentazione, contenuti educativi, senza commercio), pagina Profili
   nell'amministrazione con anteprima e valutazione. *Lavoro: medio.*
2. ✅ **Siti con tracker più in basso** (fatto). Il crawler conta gli script e i pixel di
   tracciamento di terze parti di ogni pagina (lista EasyPrivacy, scaricata
   con `scandaglio liste` come la lista SafeSearch); l'ordinamento abbassa le
   pagine che ne hanno col peso `search.tracker_weight`, il menu ⋮ dei
   risultati e la Panoramica mostrano i conteggi. *Lavoro: medio.*
3. ✅ **Siti simili** (fatto). Per ogni sito un vettore medio delle sue pagine (dai vettori
   semantici già calcolati); «siti simili a questo» nel menu ⋮ dei risultati e
   nell'amministrazione. *Lavoro: piccolo.*
4. ✅ **Scorciatoie `!bang`** (fatto). `!w roma` apre Wikipedia, `!gh scandaglio` GitHub e
   così via; elenco modificabile dall'amministrazione. *Lavoro: piccolo.*
5. ✅ **Reranker multilingue** (fatto). Un modello cross-encoder
   (mmarco-mMiniLMv2-L12-H384-v1) rilegge domanda e pagina insieme per i primi
   30 risultati e li riordina, mescolando il suo giudizio all'ordine di prima
   (sezione `[rerank]`, spento di default perché sul processore costa circa un
   secondo per ricerca). *Lavoro: medio.*
6. ✅ **Classificatore di qualità dei testi** (fatto). Una testa lineare sui
   vettori semantici multilingual-e5-small già calcolati, addestrata sui giudizi
   umani di FineWeb-C (circa 90 lingue, ODC-By), dà a ogni pagina un punteggio da
   0 a 5 sul valore del contenuto, come il classificatore di FineWeb-Edu: pochi
   secondi per tutto l'indice, in `data/quality.bin` (`scandaglio qualita`, e da
   solo dopo i vettori). L'ordinamento lo usa col peso `search.quality_weight`,
   accanto alle regole a mano; misurato anche sulle lingue diverse
   dall'inglese. *Lavoro: medio.*
7. ✅ **Insieme di prova per l'ordinamento** (fatto). Un centinaio di ricerche con i
   risultati attesi e il loro voto (`data/valutazione.toml`), il comando
   `scandaglio valuta` che misura nDCG@10, MRR, P@5 e Recall@10 confrontando più
   configurazioni, e la pagina Valutazione dell'amministrazione con la cronologia,
   i confronti e la modifica delle ricerche (base per un eventuale *learning to
   rank*). *Lavoro: medio.*

## Crawler e dati

8. ✅ **Feed RSS e Atom dei siti segnalati letti subito** (fatto) durante il crawl, per avere
   gli articoli più recenti anche senza sitemap. *Lavoro: piccolo.*
9. ✅ **Rinnovo dei siti pieni** (fatto). Un sito che ha già `max_per_host` pagine (come
   lanuovasardegna.it, riempito di articoli del 2014) non ne prende di nuove:
   sostituire le pagine più vecchie con le più recenti quando `prefer_recent` è
   attivo. *Lavoro: medio.*
10. ✅ **Riconoscimento della lingua migliore** (fatto). Il modello fastText `lid.176`
    (circa 1 MB, CC BY-SA 3.0, letto in Rust puro con `fasttext-pure-rs`), scaricato
    con `scandaglio modello lingua`, riconosce la lingua di pagine e documenti; senza
    il modello resta whatlang (`crawl.lang_model`, soglia `crawl.lang_min_prob`).
    Sulle frasi brevi di prova: 96% contro l'80% di whatlang. *Lavoro: piccolo.*
11. ✅ **Testo delle pagine una volta sola** (fatto). L'indice cerca nel testo e
    nei titoli interni senza conservarli; estratti, copia cache, fonti della
    panoramica AI, MCP, reranker e vettori li leggono dall'archivio, con una
    query per gruppo di pagine. Circa 2,2 KB in meno a pagina (2 GB su un milione
    di pagine) dopo una ricostruzione completa; la ricerca è anche più veloce.
    *Lavoro: medio.*

## Ricerca per immagini

12. ✅ **Immagini cercate per contenuto** (fatto). Con `[images]` accesa (spenta
    di serie) il modello multilingue SigLIP 2 (`google/siglip2-base-patch16-256`,
    Apache-2.0, circa 1,5 GB, in locale con candle), scaricato con
    `scandaglio modello immagini`, trasforma immagini e ricerche in vettori dello
    stesso spazio: «tramonto sul mare» trova le foto anche senza testo
    alternativo, in tutte le lingue. `scandaglio immagini` scarica con
    educazione le immagini delle pagine indicizzate (robots.txt, pausa per sito,
    quelle di Kiwix dal file ZIM) e salva i vettori in mezza precisione
    (1,5 KB per immagine), riusandoli; nella scheda Immagini le immagini trovate
    per contenuto passano dai filtri della ricerca e si fondono per posizione
    con quelle trovate per testo. Sul processore circa 0,4 s per immagine, sulla
    scheda grafica circa 20 ms. *Lavoro: grande.*

## Fatto fuori programma

- ✅ **Mappe in locale** (fatto): tile vettoriali OpenStreetMap per pacchetto,
  luoghi GeoNames, indirizzi e punti di interesse da Geofabrik cercabili, scheda
  del luogo nei risultati e nella panoramica AI, meteo, edifici e rilievo in 3D
  (con ombra morbida a terra), civici, selettore dei livelli e controlli nello
  stile delle mappe più note, avviso di mappe più recenti nella Panoramica.
- ✅ **Immagini dall'alto** (fatto): satellite ESA WorldCover (10 m) e ortofoto
  AGEA (20 cm, CC BY 4.0) preparate a regioni su una macchina a parte, con
  verifica degli zoom e potatura del satellite coperto; tutta l'Italia coperta (zoom 0–17).
- ✅ **Voti alla panoramica AI** (fatto): scheda in Valutazione con totali, voti
  per modello e risposte non utili da trasformare in ricerche di prova.
- ✅ **Contenuti di Kiwix** (fatto): Wikipedia e gli altri progetti Wikimedia,
  Stack Exchange (solo le domande), DevDocs e siti archiviati con zimit dai file
  ZIM, scelti dal catalogo nell'amministrazione (menu lingua e progetto), con
  scaricamento verificato (SHA-256), fuori dai limiti del crawler; «Leggi
  offline» (la voce letta dal file, solo se c'è davvero, spiegato in Come
  cercare), le immagini delle voci nella scheda Immagini con miniature lette dal
  file ZIM.
- ✅ **Backup e ripristino** (fatto): `scandaglio backup` (archivio e
  impostazioni con copie coerenti, configurazione, file di stato; completo con
  indice e vettori; manifesto con impronte SHA-256, rotazione, pianificazione) e
  `scandaglio ripristina` (verifica, poi con conferma rimette i file lasciando da
  parte quelli di prima); scheda Backup nell'amministrazione.
- ✅ **Panoramica AI più attinente** (fatto): fonti con prima la voce
  enciclopedica dell'argomento e le pagine nella lingua di chi cerca, istruzioni
  per partire dalla definizione e ignorare le fonti fuori tema; confronto misurato
  fra quantizzazioni del modello locale (Q4_K_M tenuto: Q8_0 quasi il doppio più
  lento per un guadagno minimo).
- ✅ **Mappa nello stile delle mappe più note** (fatto): selettore dei livelli,
  crediti compatti, scala e pulsanti; menu ⋮ dei risultati non più tagliato.
- ✅ **Conteggi di Kiwix a parte** (fatto): in amministrazione archivio, siti,
  date, pagine al giorno e tracker sono solo del crawler, con una barra
  «pacchetti offline» e la colonna «Offline» nell'elenco dei siti; in homepage e
  nelle statistiche quante delle pagine indicizzate vengono dai pacchetti.
- ✅ **Conversazione AI che continua** (fatto): passando dalla panoramica alla
  modalità AI le risposte già scritte restano (si vedono e sono nel contesto);
  una domanda nuova comincia una conversazione nuova.
- ✅ **La ricerca resta nella scheda** (fatto): una nuova ricerca da Immagini,
  Notizie o Video resta lì invece di tornare su Tutti.
- ✅ **Nomi nelle lingue dell'interfaccia sulla mappa** (fatto): punti di
  interesse cercati e mostrati col nome tradotto, vie tradotte (dall'indirizzo o
  dalla strada vicina con lo stesso nome), comuni coi nomi di GeoNames.
- ✅ **Logo «Eco», effetti e aspetto della home** (fatto): il piombo con l'eco
  del sonar, icona della scheda, robots.txt e sitemap.xml; effetti onda,
  particelle, ricerche o carta nautica e tema chiaro/scuro dal pannello «Aspetto».
- ✅ **Modalità offline** (fatto): dall'amministrazione, solo le pagine dei
  pacchetti scaricati, link alla copia offline e cifre coerenti.
- ✅ **Home leggera e stile comune** (fatto): logo e ricerca a tutto schermo,
  pochi link in alto e in fondo, stessa testata e piè di pagina in tutte le pagine.
- ✅ **Barra di Scandaglio sulle pagine offline** (fatto): home, ricerca nel
  pacchetto, pagina originale e indice del pacchetto.
- ✅ **Ricerca immagini più pertinente** (fatto): didascalie con tutte le parole o
  pagine sull'argomento, niente ripiego su parole sparse.
