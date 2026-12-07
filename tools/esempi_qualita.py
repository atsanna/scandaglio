#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
"""Esempi per addestrare e provare la testa del classificatore di qualità.

Scarica (solo libreria standard) due insiemi di giudizi umani sul valore
educativo delle pagine web, entrambi con licenza ODC-By 1.0, e li scrive in
JSONL, una riga per esempio: {"text": ..., "score": 0-5, "lang": ...}.

  addestramento: data-is-better-together/fineweb-c (45.000 pagine di Common
                 Crawl in circa 90 lingue, giudicate da volontari; niente
                 inglese), solo le lingue presenti nell'indice (LINGUE)
  prova:         JQL-AI/JQL-Human-Edu-Annotations (511 pagine inglesi giudicate
                 da tre persone, con le traduzioni nelle altre lingue): solo per
                 misurare, le traduzioni sono fatte da DeepL e GPT-4o

Scala comune: 0 contenuto problematico (spam, testo rotto, pornografia),
1 nessun valore, 2 minimo, 3 di base, 4 buono, 5 eccellente. FineWeb-C usa le
etichette; JQL la scala additiva 0-5 di FineWeb-Edu, a cui si aggiunge 1 per
avvicinarla (lì 0 vuol dire «nessun valore», non «problematico»; 5 resta 5).

Uso:
  python3 -I tools/esempi_qualita.py addestramento esempi.jsonl [--tutte]
  python3 -I tools/esempi_qualita.py prova prova.jsonl [en it de ...]

Poi: scandaglio qualita --addestra esempi.jsonl --prova prova.jsonl
"""

import json
import sys
import time
import urllib.request

FINEWEB_C = "https://datasets-server.huggingface.co/rows?dataset=data-is-better-together/fineweb-c&config=default&split=train&offset={}&length=100"
JQL = "https://huggingface.co/datasets/JQL-AI/JQL-Human-Edu-Annotations/resolve/main/human_aggregated_scores/511_test_documents_educational_content_{}.jsonl"
# Lingue di JQL (nome del file): le principali dell'indice.
JQL_FILES = {"en": "en", "de": "de_deepl", "es": "es_deepl", "fr": "fr_deepl", "it": "it_deepl", "pt": "pt_openai",
             "nl": "nl_deepl", "pl": "pl_deepl", "sv": "sv_deepl", "tr": "tr_deepl", "uk": "uk_deepl", "zh": "zho_deepl"}
# Lingue tenute per l'addestramento: quelle con almeno lo 0,2% delle pagine
# dell'indice di riferimento (codici di FineWeb-C). Nelle lingue rare, dove il
# riconoscimento della lingua sbaglia spesso, l'etichetta «problematico» vuol
# dire soprattutto «lingua sbagliata»: insegnerebbe alla testa a riconoscere la
# lingua invece del valore del testo. Con --tutte si tengono tutte.
LINGUE = {"spa", "deu", "rus", "fra", "jpn", "cmn", "ita", "por", "pol", "nld", "ces", "ind", "tur", "vie", "kor", "swe",
          "ukr", "arb", "ron", "hun", "fas", "dan", "slk", "fin", "tha", "nob", "cat", "srp", "bul", "hin", "lit", "ekk"}
LABELS = {"Problematic Content": 0, "None": 1, "Minimal": 2, "Basic": 3, "Good": 4, "Excellent": 5}
# Testo tenuto per ogni esempio: il modello ne legge comunque solo l'inizio.
MAX_CHARS = 3000
UA = {"User-Agent": "scandaglio-esempi-qualita"}


def get(url):
    for attempt in range(10):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=60) as r:
                return r.read()
        except Exception as e:  # rete o limite di richieste (429): si riprova con calma
            err = e
            time.sleep(min(15 * (attempt + 1), 120))
    raise err


def training(out, all_langs):
    # Si riprende da dove si era arrivati (out.offset), se il lavoro si era fermato.
    n = skipped = 0
    try:
        offset = int(open(out + ".offset").read())
    except (OSError, ValueError):
        offset = 0
    total = None
    with open(out, "a" if offset else "w", encoding="utf-8") as w:
        while total is None or offset < total:
            d = json.loads(get(FINEWEB_C.format(offset)))
            total = d["num_rows_total"]
            for r in d["rows"]:
                row = r["row"]
                lang = row["language_code"].split("_")[0]
                # Le etichette speciali sono scritte fra punti esclamativi («❗ Problematic Content ❗»);
                # «Wrong language» riguarda il riconoscimento della lingua, non il contenuto.
                labels = [x.strip("❗ ") for x in row["educational_value_labels"]]
                vals = [LABELS[x] for x in labels if x in LABELS]
                if not vals or not row["text"].strip() or not (all_langs or lang in LINGUE):
                    skipped += 1
                    continue
                w.write(json.dumps({"text": row["text"][:MAX_CHARS], "score": sum(vals) / len(vals), "lang": lang}, ensure_ascii=False) + "\n")
                n += 1
            offset += 100
            w.flush()
            open(out + ".offset", "w").write(str(offset))
            print(f"\r{offset}/{total}", end="", file=sys.stderr)
            time.sleep(1.0)
    print(f"\n{n} esempi, {skipped} scartati", file=sys.stderr)


def test(out, langs):
    with open(out, "w", encoding="utf-8") as w:
        for lang in langs:
            for line in get(JQL.format(JQL_FILES[lang])).decode("utf-8").splitlines():
                if line.strip():
                    r = json.loads(line)
                    w.write(json.dumps({"text": r["text"][:MAX_CHARS], "score": min(float(r["score"]) + 1.0, 5.0), "lang": lang}, ensure_ascii=False) + "\n")
            print(lang, file=sys.stderr)


if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "addestramento":
        training(sys.argv[2], "--tutte" in sys.argv[3:])
    elif len(sys.argv) >= 3 and sys.argv[1] == "prova":
        test(sys.argv[2], sys.argv[3:] or list(JQL_FILES))
    else:
        sys.exit(__doc__)
