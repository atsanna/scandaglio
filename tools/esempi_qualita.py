#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
"""Examples to train and test the head of the quality classifier.

Downloads (standard library only) two sets of human judgements on the
educational value of web pages, both under the ODC-By 1.0 license, and writes
them as JSONL, one line per example: {"text": ..., "score": 0-5, "lang": ...}.

  addestramento: data-is-better-together/fineweb-c (45,000 Common Crawl pages
                 in about 90 languages, judged by volunteers; no English),
                 only the languages present in the index (LINGUE)
  prova:         JQL-AI/JQL-Human-Edu-Annotations (511 English pages judged by
                 three people, with translations into other languages): for
                 measuring only; the translations are made by DeepL and GPT-4o

Common scale: 0 problematic content (spam, broken text, pornography),
1 no value, 2 minimal, 3 basic, 4 good, 5 excellent. FineWeb-C uses the
labels; JQL uses FineWeb-Edu's additive 0-5 scale, to which 1 is added to
bring it closer (there 0 means "no value", not "problematic"; 5 stays 5).

Usage:
  python3 -I tools/esempi_qualita.py addestramento esempi.jsonl [--tutte]
  python3 -I tools/esempi_qualita.py prova prova.jsonl [en it de ...]

Then: scandaglio quality --train esempi.jsonl --test prova.jsonl
"""

import json
import sys
import time
import urllib.request

FINEWEB_C = "https://datasets-server.huggingface.co/rows?dataset=data-is-better-together/fineweb-c&config=default&split=train&offset={}&length=100"
JQL = "https://huggingface.co/datasets/JQL-AI/JQL-Human-Edu-Annotations/resolve/main/human_aggregated_scores/511_test_documents_educational_content_{}.jsonl"
# JQL languages (file name): the main ones in the index.
JQL_FILES = {"en": "en", "de": "de_deepl", "es": "es_deepl", "fr": "fr_deepl", "it": "it_deepl", "pt": "pt_openai",
             "nl": "nl_deepl", "pl": "pl_deepl", "sv": "sv_deepl", "tr": "tr_deepl", "uk": "uk_deepl", "zh": "zho_deepl"}
# Languages kept for training: those with at least 0.2% of the pages of the
# reference index (FineWeb-C codes). In rare languages, where language
# detection is often wrong, the "problematic" label mostly means "wrong
# language": it would teach the head to recognize the language instead of the
# value of the text. With --tutte all of them are kept.
LINGUE = {"spa", "deu", "rus", "fra", "jpn", "cmn", "ita", "por", "pol", "nld", "ces", "ind", "tur", "vie", "kor", "swe",
          "ukr", "arb", "ron", "hun", "fas", "dan", "slk", "fin", "tha", "nob", "cat", "srp", "bul", "hin", "lit", "ekk"}
LABELS = {"Problematic Content": 0, "None": 1, "Minimal": 2, "Basic": 3, "Good": 4, "Excellent": 5}
# Text kept for each example: the model only reads the beginning anyway.
MAX_CHARS = 3000
UA = {"User-Agent": "scandaglio-esempi-qualita"}


def get(url):
    for attempt in range(10):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=60) as r:
                return r.read()
        except Exception as e:  # network or rate limit (429): retry calmly
            err = e
            time.sleep(min(15 * (attempt + 1), 120))
    raise err


def training(out, all_langs):
    # Resume from where we left off (out.offset), if the job had stopped.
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
                # Special labels are written between exclamation marks ("❗ Problematic Content ❗");
                # "Wrong language" is about language detection, not content.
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
    print(f"\n{n} examples, {skipped} discarded", file=sys.stderr)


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
