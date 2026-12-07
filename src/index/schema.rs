// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Campi dell'indice tantivy.

use crate::text::{self, STEM_LANGS, WORDS};
use tantivy::schema::{
    IndexRecordOption, Schema, TextFieldIndexing, TextOptions, FAST, INDEXED, STORED, STRING,
};

pub(crate) fn schema() -> Schema {
    let mut sb = Schema::builder();
    let words = TextOptions::default().set_indexing_options(
        TextFieldIndexing::default()
            .set_tokenizer(WORDS)
            .set_index_option(IndexRecordOption::WithFreqsAndPositions),
    );
    sb.add_u64_field("id", INDEXED | STORED | FAST);
    sb.add_text_field("url", STORED);
    sb.add_text_field("url_words", words.clone());
    sb.add_text_field("host", STRING | STORED | FAST);
    sb.add_text_field("host_suffix", STRING);
    sb.add_text_field("lang", STRING | STORED);
    sb.add_text_field("title", words.clone().set_stored());
    sb.add_text_field("description", words.clone().set_stored());
    // Titoli interni e testo si cercano ma non si conservano: si leggono
    // dall'archivio quando servono (estratti, copia cache, fonti), vedi pagetext.
    sb.add_text_field("headings", words.clone());
    sb.add_text_field("body", words.clone());
    sb.add_text_field("anchor", words);
    for (code, _) in STEM_LANGS {
        let name = text::stem_field_name(code);
        let opts = TextOptions::default().set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer(&name)
                .set_index_option(IndexRecordOption::WithFreqs),
        );
        sb.add_text_field(&name, opts);
    }
    sb.add_f64_field("pagerank", STORED | FAST);
    sb.add_u64_field("depth", FAST);
    // Data per il filtro temporale: solo pagine che dichiarano quando sono state
    // pubblicate (le altre restano fuori dai filtri per data).
    sb.add_i64_field("date", INDEXED | FAST | STORED);
    // Data di pubblicazione dichiarata dalla pagina (0 = sconosciuta), da mostrare.
    sb.add_i64_field("published", STORED | FAST);
    sb.add_u64_field("lang_code", FAST);
    sb.add_i64_field("fetched", STORED);
    // Dati strutturati (JSON), immagine di anteprima, immagini (JSON) e loro testi.
    sb.add_text_field("rich", STORED);
    // Tipo di contenuto dai dati strutturati (video, ricetta, evento…), per le schede.
    sb.add_text_field("kind", STRING);
    // Tipo di file (html, pdf…), sito per adulti secondo la lista SafeSearch (1/0),
    // qualità della pagina (1 normale, meno per pagine scadenti).
    sb.add_text_field("filetype", STRING | STORED);
    sb.add_u64_field("adult", INDEXED | FAST);
    sb.add_f64_field("quality", FAST | STORED);
    // Tracker di terze parti della pagina (-1 = non si sa), per l'ordinamento.
    // Gli indici costruiti prima non hanno il campo: la ricerca li tratta come «non si sa».
    sb.add_i64_field("trackers", FAST | STORED);
    sb.add_text_field("og_image", STORED);
    sb.add_text_field("images", STORED);
    sb.add_text_field("img_alt", TextOptions::default().set_indexing_options(
        TextFieldIndexing::default().set_tokenizer(WORDS).set_index_option(IndexRecordOption::WithFreqsAndPositions),
    ));
    sb.build()
}
