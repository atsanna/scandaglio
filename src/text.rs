//! Analisi del testo multilingue: tokenizzatore Unicode (UAX #29), analizzatori
//! per lo stemming di 18 lingue, mappatura dei codici lingua e simhash.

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

/// Converte i codici ISO 639-3 di whatlang nei codici a due lettere, dove esistono.
pub fn iso3_to_2(c: &str) -> &str {
    match c {
        "eng" => "en", "ita" => "it", "fra" => "fr", "deu" => "de", "spa" => "es",
        "por" => "pt", "rus" => "ru", "ukr" => "uk", "pol" => "pl", "nld" => "nl",
        "swe" => "sv", "dan" => "da", "nob" => "no", "fin" => "fi", "ell" => "el",
        "tur" => "tr", "ara" => "ar", "heb" => "he", "hin" => "hi", "ben" => "bn",
        "jpn" => "ja", "cmn" => "zh", "kor" => "ko", "tha" => "th", "vie" => "vi",
        "ind" => "id", "ces" => "cs", "slk" => "sk", "hun" => "hu", "ron" => "ro",
        "bul" => "bg", "hrv" => "hr", "srp" => "sr", "slv" => "sl", "lit" => "lt",
        "lav" => "lv", "est" => "et", "cat" => "ca", "pes" => "fa", "urd" => "ur",
        "tam" => "ta", "tel" => "te", "mar" => "mr", "guj" => "gu", "kan" => "kn",
        "mal" => "ml", "pan" => "pa", "epo" => "eo", "afr" => "af", "bel" => "be",
        "aze" => "az", "kat" => "ka", "hye" => "hy", "yid" => "yi", "lat" => "la",
        "tgl" => "tl", "jav" => "jv", "zul" => "zu", "khm" => "km", "mya" => "my",
        "sin" => "si", "amh" => "am", "nep" => "ne", "ori" => "or", "uzb" => "uz",
        "tuk" => "tk", "aka" => "ak", "sna" => "sn", "cym" => "cy", "gle" => "ga",
        "eus" => "eu", "glg" => "gl", "mkd" => "mk", "msa" => "ms",
        other => other,
    }
}

/// Nome leggibile (in italiano) delle lingue più comuni, per l'interfaccia.
pub fn lang_name(code: &str) -> &str {
    match code {
        "it" => "italiano", "en" => "inglese", "fr" => "francese", "de" => "tedesco",
        "es" => "spagnolo", "pt" => "portoghese", "ru" => "russo", "ja" => "giapponese",
        "zh" => "cinese", "ar" => "arabo", "nl" => "olandese", "pl" => "polacco",
        "sv" => "svedese", "uk" => "ucraino", "ko" => "coreano", "tr" => "turco",
        "el" => "greco", "he" => "ebraico", "hi" => "hindi", "fa" => "persiano",
        "cs" => "ceco", "ro" => "rumeno", "hu" => "ungherese", "fi" => "finlandese",
        "da" => "danese", "no" => "norvegese", "id" => "indonesiano", "vi" => "vietnamita",
        "th" => "thailandese", "ca" => "catalano", "la" => "latino", "eo" => "esperanto",
        "tl" => "tagalog", "jv" => "giavanese", "my" => "birmano", "zu" => "zulu", "am" => "amarico",
        "ak" => "akan", "hr" => "croato", "sl" => "sloveno", "sr" => "serbo", "sn" => "shona",
        "bn" => "bengalese", "bg" => "bulgaro", "be" => "bielorusso", "et" => "estone",
        "lt" => "lituano", "lv" => "lettone", "sk" => "slovacco", "hy" => "armeno", "ka" => "georgiano",
        "az" => "azero", "kk" => "kazako", "uz" => "uzbeco", "ms" => "malese", "ta" => "tamil",
        "te" => "telugu", "mr" => "marathi", "ur" => "urdu", "ne" => "nepalese", "si" => "singalese",
        "km" => "khmer", "gl" => "galiziano", "eu" => "basco", "cy" => "gallese", "ga" => "irlandese",
        "mk" => "macedone", "sq" => "albanese", "is" => "islandese", "af" => "afrikaans",
        "sw" => "swahili", "yo" => "yoruba", "ha" => "hausa", "so" => "somalo", "ml" => "malayalam",
        "kn" => "kannada", "gu" => "gujarati", "pa" => "punjabi", "or" => "oriya", "sc" => "sardo",
        "lb" => "lussemburghese", "fy" => "frisone", "br" => "bretone", "oc" => "occitano",
        "bs" => "bosniaco", "mn" => "mongolo", "ky" => "kirghiso", "tg" => "tagico", "ps" => "pashto",
        "ku" => "curdo", "yi" => "yiddish", "mt" => "maltese", "gd" => "gaelico scozzese",
        "ast" => "asturiano", "nap" => "napoletano", "scn" => "siciliano", "vec" => "veneto",
        "lmo" => "lombardo", "pms" => "piemontese", "fur" => "friulano", "lij" => "ligure",
        other => other,
    }
}

/// Codice lingua impacchettato in un intero, per confronti veloci nel ranking.
pub fn lang_code(s: &str) -> u64 {
    s.bytes().take(8).fold(0u64, |acc, b| (acc << 8) | b as u64)
}

pub fn fnv64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Simhash a 64 bit su terne di parole consecutive: testi quasi uguali
/// danno impronte che differiscono per pochi bit.
pub fn simhash(text: &str) -> u64 {
    let words: Vec<String> = text.unicode_words().take(8000).map(|w| w.to_lowercase()).collect();
    let mut v = [0i32; 64];
    let mut add = |h: u64| {
        for (i, slot) in v.iter_mut().enumerate() {
            if (h >> i) & 1 == 1 {
                *slot += 1;
            } else {
                *slot -= 1;
            }
        }
    };
    if words.len() >= 3 {
        for w in words.windows(3) {
            add(fnv64(&w.join(" ")));
        }
    } else {
        for w in &words {
            add(fnv64(w));
        }
    }
    let mut out = 0u64;
    for (i, slot) in v.iter().enumerate() {
        if *slot > 0 {
            out |= 1 << i;
        }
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

    #[test]
    fn simhash_vicini() {
        let a = "il gatto dorme sul divano rosso del salotto tutto il giorno";
        let b = "il gatto dorme sul divano rosso del salotto tutto il pomeriggio";
        assert!((simhash(a) ^ simhash(b)).count_ones() < 20);
    }
}
