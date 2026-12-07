// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Fields of the tantivy index.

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
    // Headings and text are searched but not stored: they are read from the
    // archive when needed (snippets, cached copy, sources), see pagetext.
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
    // Date for the time filter: only pages that declare when they were
    // published (the others stay out of the date filters).
    sb.add_i64_field("date", INDEXED | FAST | STORED);
    // Publication date declared by the page (0 = unknown), for display.
    sb.add_i64_field("published", STORED | FAST);
    sb.add_u64_field("lang_code", FAST);
    sb.add_i64_field("fetched", STORED);
    // Structured data (JSON), preview image, images (JSON) and their texts.
    sb.add_text_field("rich", STORED);
    // Content type from the structured data (video, recipe, event…), for the cards.
    sb.add_text_field("kind", STRING);
    // File type (html, pdf…), adult site according to the SafeSearch list (1/0),
    // page quality (1 normal, less for poor pages).
    sb.add_text_field("filetype", STRING | STORED);
    sb.add_u64_field("adult", INDEXED | FAST);
    sb.add_f64_field("quality", FAST | STORED);
    // Third-party trackers of the page (-1 = unknown), for ranking.
    // Indexes built earlier lack the field: search treats them as "unknown".
    sb.add_i64_field("trackers", FAST | STORED);
    sb.add_text_field("og_image", STORED);
    sb.add_text_field("images", STORED);
    sb.add_text_field("img_alt", TextOptions::default().set_indexing_options(
        TextFieldIndexing::default().set_tokenizer(WORDS).set_index_option(IndexRecordOption::WithFreqsAndPositions),
    ));
    sb.build()
}
