# Prossimi passi

Idee raccolte per Scandaglio, in ordine di priorità indicativa. Ogni voce dice
cosa fa, perché serve e quanto lavoro richiede a occhio. Le idee prese da altri
progetti (per esempio Stract, AGPL-3.0) sono solo idee: nessun codice copiato.

## Ordinamento e risultati

1. **Profili di ordinamento** (ispirati alle «optics» di Stract). Regole
   salvate e scelte da chi cerca o dall'amministrazione: «solo blog», «solo
   contenuti educativi», «più peso alle notizie recenti», «niente siti di
   commercio». Ogni profilo combina filtri (siti, lingue, tipi di pagina) e pesi
   dei segnali (PageRank, freschezza, qualità, semantica). Pagina nuova
   nell'amministrazione, menu nella ricerca. *Lavoro: medio.*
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
7. **Insieme di prova per l'ordinamento.** Un centinaio di ricerche con i
   risultati attesi, per misurare se una modifica migliora o peggiora (base per un
   eventuale *learning to rank*). *Lavoro: medio.*

## Crawler e dati

8. ✅ **Feed RSS e Atom dei siti segnalati letti subito** (fatto) durante il crawl, per avere
   gli articoli più recenti anche senza sitemap. *Lavoro: piccolo.*
9. ✅ **Rinnovo dei siti pieni** (fatto). Un sito che ha già `max_per_host` pagine (come
   lanuovasardegna.it, riempito di articoli del 2014) non ne prende di nuove:
   sostituire le pagine più vecchie con le più recenti quando `prefer_recent` è
   attivo. *Lavoro: medio.*
10. **Riconoscimento della lingua migliore** (modello fastText `lid.176`, circa 1 MB):
    più preciso sui testi brevi, per quote, filtri e doppioni tradotti. *Lavoro: piccolo.*
11. **Testo delle pagine una volta sola.** Oggi il testo sta sia nell'archivio sia
    nell'indice: leggendo estratti e copia cache dall'archivio l'indice scende di
    circa 2 GB. *Lavoro: medio.*

## Ricerca per immagini

12. **Immagini cercate per contenuto** con un modello tipo CLIP multilingue
    («tramonto sul mare» trova le foto anche senza testo alternativo). Richiede di
    scaricare e analizzare le immagini: il più costoso in traffico e calcolo.
    *Lavoro: grande.*
