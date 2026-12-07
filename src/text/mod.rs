// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Analisi del testo multilingue: tokenizzatore Unicode (UAX #29) e
//! analizzatori con stemming per 18 lingue.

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

/// Analizzatore principale: parole Unicode, minuscole, accenti rimossi.
pub const WORDS: &str = "words";

/// Lingue con stemmer disponibile (codice ISO 639-1 → algoritmo).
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

/// Tokenizzatore basato sui confini di parola Unicode (UAX #29).
/// Le lingue senza spazi (cinese, giapponese) producono un token per ideogramma:
/// le query su più ideogrammi diventano ricerche di frase.
/// Gli apostrofi spezzano la parola ("l'acqua" → "l", "acqua").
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

/// Registra gli analizzatori sull'indice: vanno registrati sia in scrittura sia in lettura.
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

/// Applica un analizzatore registrato e restituisce i token prodotti.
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
    fn apostrofi_e_cjk() {
        assert_eq!(toks("l'acqua è buona"), vec!["l", "acqua", "è", "buona"]);
        assert_eq!(toks("東京タワー"), vec!["東", "京", "タワー"]);
    }
}
