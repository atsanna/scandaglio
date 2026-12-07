// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Multilingual text analysis: Unicode tokenizer (UAX #29) and
//! stemming analyzers for 18 languages.

mod lang;
pub mod langid;
mod simhash;

pub use lang::{iso3_to_2, lang_code, lang_name};
pub use simhash::{fnv64, simhash};

use tantivy::tokenizer::{
    AsciiFoldingFilter, Language, LowerCaser, RemoveLongFilter, Stemmer, TextAnalyzer, Token,
    TokenStream, Tokenizer,
};
use tantivy::Index;
use unicode_segmentation::UnicodeSegmentation;

/// Main analyzer: Unicode words, lowercased, accents removed.
pub const WORDS: &str = "words";

/// Languages with an available stemmer (ISO 639-1 code → algorithm).
pub const STEM_LANGS: &[(&str, Language)] = &[
    ("ar", Language::Arabic),
    ("da", Language::Danish),
    ("nl", Language::Dutch),
    ("en", Language::English),
    ("fi", Language::Finnish),
    ("fr", Language::French),
    ("de", Language::German),
    ("el", Language::Greek),
    ("hu", Language::Hungarian),
    ("it", Language::Italian),
    ("no", Language::Norwegian),
    ("pt", Language::Portuguese),
    ("ro", Language::Romanian),
    ("ru", Language::Russian),
    ("es", Language::Spanish),
    ("sv", Language::Swedish),
    ("ta", Language::Tamil),
    ("tr", Language::Turkish),
];

pub fn stem_field_name(code: &str) -> String {
    format!("stem_{code}")
}

/// Tokenizer based on Unicode word boundaries (UAX #29).
/// Languages without spaces (Chinese, Japanese) produce one token per ideogram:
/// queries spanning several ideograms become phrase searches.
/// Apostrophes split the word ("l'acqua" → "l", "acqua").
#[derive(Clone, Default)]
pub struct WordTokenizer {
    token: Token,
    spans: Vec<(usize, usize)>,
}

pub struct WordTokenStream<'a> {
    text: &'a str,
    spans: &'a [(usize, usize)],
    idx: usize,
    token: &'a mut Token,
}

impl Tokenizer for WordTokenizer {
    type TokenStream<'a> = WordTokenStream<'a>;

    fn token_stream<'a>(&'a mut self, text: &'a str) -> WordTokenStream<'a> {
        let WordTokenizer { token, spans } = self;
        token.reset();
        spans.clear();
        for (off, w) in text.unicode_word_indices() {
            let mut start = 0;
            for (i, c) in w.char_indices() {
                if c == '\'' || c == '’' {
                    if i > start {
                        spans.push((off + start, off + i));
                    }
                    start = i + c.len_utf8();
                }
            }
            if start < w.len() {
                spans.push((off + start, off + w.len()));
            }
        }
        let spans: &'a [(usize, usize)] = spans;
        WordTokenStream {
            text,
            spans,
            idx: 0,
            token,
        }
    }
}

impl TokenStream for WordTokenStream<'_> {
    fn advance(&mut self) -> bool {
        if self.idx >= self.spans.len() {
            return false;
        }
        let (s, e) = self.spans[self.idx];
        self.idx += 1;
        self.token.offset_from = s;
        self.token.offset_to = e;
        self.token.position = self.token.position.wrapping_add(1);
        self.token.text.clear();
        self.token.text.push_str(&self.text[s..e]);
        true
    }

    fn token(&self) -> &Token {
        self.token
    }

    fn token_mut(&mut self) -> &mut Token {
        self.token
    }
}

/// Registers the analyzers on the index: they must be registered both for writing and for reading.
pub fn register_tokenizers(index: &Index) {
    let words = TextAnalyzer::builder(WordTokenizer::default())
        .filter(RemoveLongFilter::limit(48))
        .filter(LowerCaser)
        .filter(AsciiFoldingFilter)
        .build();
    index.tokenizers().register(WORDS, words);
    for (code, lang) in STEM_LANGS {
        let a = TextAnalyzer::builder(WordTokenizer::default())
            .filter(RemoveLongFilter::limit(48))
            .filter(LowerCaser)
            .filter(Stemmer::new(*lang))
            .filter(AsciiFoldingFilter)
            .build();
        index.tokenizers().register(&stem_field_name(code), a);
    }
}

/// Applies a registered analyzer and returns the tokens it produces.
pub fn analyze(index: &Index, analyzer: &str, text: &str) -> Vec<String> {
    let Some(mut a) = index.tokenizers().get(analyzer) else {
        return Vec::new();
    };
    let mut ts = a.token_stream(text);
    let mut out = Vec::new();
    while ts.advance() {
        out.push(ts.token().text.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(text: &str) -> Vec<String> {
        let mut t = WordTokenizer::default();
        let mut s = t.token_stream(text);
        let mut out = vec![];
        while s.advance() {
            out.push(s.token().text.clone());
        }
        out
    }

    #[test]
    fn apostrophes_and_cjk() {
        assert_eq!(toks("l'acqua è buona"), vec!["l", "acqua", "è", "buona"]);
        assert_eq!(toks("東京タワー"), vec!["東", "京", "タワー"]);
    }
}
