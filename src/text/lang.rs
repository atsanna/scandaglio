// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Codici e nomi delle lingue.

/// Converte i codici ISO 639-3 di whatlang nei codici a due lettere, dove esistono.
pub fn iso3_to_2(c: &str) -> &str {
    match c {
        "eng" => "en", "ita" => "it", "fra" => "fr", "deu" => "de", "spa" => "es",
        "por" => "pt", "rus" => "ru", "ukr" => "uk", "pol" => "pl", "nld" => "nl",
        "swe" => "sv", "dan" => "da", "nob" => "no", "fin" => "fi", "ell" => "el",
        "tur" => "tr", "ara" => "ar", "heb" => "he", "hin" => "hi", "ben" => "bn",
        "jpn" => "ja", "cmn" | "zho" => "zh", "kor" => "ko", "tha" => "th", "vie" => "vi",
        "ind" => "id", "ces" => "cs", "slk" => "sk", "hun" => "hu", "ron" => "ro",
        "bul" => "bg", "hrv" => "hr", "srp" => "sr", "slv" => "sl", "lit" => "lt",
        "lav" => "lv", "est" => "et", "cat" => "ca", "pes" => "fa", "urd" => "ur",
        "tam" => "ta", "tel" => "te", "mar" => "mr", "guj" => "gu", "kan" => "kn",
        "mal" => "ml", "pan" => "pa", "epo" => "eo", "afr" => "af", "bel" => "be",
        "aze" => "az", "kat" => "ka", "hye" => "hy", "yid" => "yi", "lat" => "la",
        "tgl" => "tl", "jav" => "jv", "zul" => "zu", "khm" => "km", "mya" => "my",
        "sin" => "si", "amh" => "am", "nep" => "ne", "ori" => "or", "uzb" => "uz",
        "tuk" => "tk", "aka" => "ak", "sna" => "sn", "cym" => "cy", "gle" => "ga",
        "eus" => "eu", "glg" => "gl", "mkd" => "mk", "msa" | "zsm" => "ms",
        "isl" => "is", "sqi" => "sq", "bos" => "bs", "kaz" => "kk", "mon" => "mn",
        "swa" => "sw", "fil" => "tl", "nno" => "nn", "ltz" => "lb", "mlt" => "mt",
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
