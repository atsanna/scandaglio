// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Il file delle valutazioni (data/valutazione.toml): le ricerche di prova con
//! i risultati attesi e il loro voto. Si scrive a mano o dall'amministrazione;
//! se manca si usa quello incluso nell'eseguibile (valutazione.toml del
//! progetto), che viene copiato nella cartella dei dati alla prima esecuzione.

use super::pattern::{Expected, Kind};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const FILE: &str = "valutazione.toml";
/// L'insieme di partenza, incluso nell'eseguibile.
pub const SEED: &str = include_str!("../../valutazione.toml");

/// Tipo di ricerca: si cerca un sito preciso o un'informazione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryKind {
    Nav,
    Info,
}

impl QueryKind {
    pub const ALL: [QueryKind; 2] = [QueryKind::Nav, QueryKind::Info];

    pub fn key(self) -> &'static str {
        match self {
            QueryKind::Nav => "nav",
            QueryKind::Info => "info",
        }
    }

    pub fn from_key(s: &str) -> Option<QueryKind> {
        QueryKind::ALL.into_iter().find(|k| k.key() == s)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub text: String,
    /// Lingua di chi cerca (codice a due lettere): è la lingua dell'interfaccia nella ricerca di prova.
    pub lang: String,
    pub kind: QueryKind,
    pub notes: String,
    /// Vuoto: nell'indice non c'è una buona risposta (si guarda che il motore non ne inventi).
    pub expected: Vec<Expected>,
}

impl Query {
    /// Identità della ricerca fra un'esecuzione e l'altra: lingua e testo.
    pub fn id(&self) -> String {
        id_of(&self.lang, &self.text)
    }
}

pub fn id_of(lang: &str, text: &str) -> String {
    format!("{}:{}", lang.trim().to_lowercase(), text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(default)]
    query: Vec<RawQuery>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawQuery {
    text: String,
    lang: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    expected: Vec<RawExpected>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExpected {
    url: Option<String>,
    prefix: Option<String>,
    host: Option<String>,
    grade: u8,
}

/// Controlla una ricerca (testo, lingua, voti) prima di accettarla.
pub fn check(q: &Query) -> Result<()> {
    let where_ = q.text.trim();
    anyhow::ensure!(!where_.is_empty(), "una ricerca senza testo");
    anyhow::ensure!(
        (2..=3).contains(&q.lang.len()) && q.lang.chars().all(|c| c.is_ascii_lowercase()),
        "«{where_}»: lingua «{}» non valida (codice di due lettere, per esempio it)",
        q.lang
    );
    for e in &q.expected {
        anyhow::ensure!((1..=3).contains(&e.grade), "«{where_}»: il voto va da 1 a 3, non {}", e.grade);
        anyhow::ensure!(!e.value.trim().is_empty(), "«{where_}»: risultato atteso vuoto");
    }
    Ok(())
}

pub fn parse(text: &str) -> Result<Vec<Query>> {
    let raw: RawFile = toml::from_str(text)?;
    let mut out: Vec<Query> = Vec::with_capacity(raw.query.len());
    for r in raw.query {
        let kind = match r.kind.as_deref() {
            None => QueryKind::Info,
            Some(k) => QueryKind::from_key(k).with_context(|| format!("«{}»: tipo «{k}» sconosciuto (nav o info)", r.text))?,
        };
        let mut expected = Vec::new();
        for e in r.expected {
            let (kind, value) = match (e.url, e.prefix, e.host) {
                (Some(v), None, None) => (Kind::Url, v),
                (None, Some(v), None) => (Kind::Prefix, v),
                (None, None, Some(v)) => (Kind::Host, v),
                _ => bail!("«{}»: ogni risultato atteso ha uno solo fra url, prefix e host", r.text),
            };
            expected.push(Expected { kind, value: value.trim().to_string(), grade: e.grade });
        }
        let q = Query { text: r.text.trim().to_string(), lang: r.lang.trim().to_lowercase(), kind, notes: r.notes.trim().to_string(), expected };
        check(&q)?;
        anyhow::ensure!(!out.iter().any(|o| o.id() == q.id()), "«{}» ({}) compare due volte", q.text, q.lang);
        out.push(q);
    }
    Ok(out)
}

/// Una stringa TOML con le virgolette e gli escape giusti.
fn quoted(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

const HEADER: &str = "# Insieme di prova per l'ordinamento di Scandaglio (scandaglio valuta).
#
# Ogni [[query]] è una ricerca: text, lang (lingua di chi cerca), kind (nav =
# si cerca un sito preciso, info = un'informazione), notes, e i risultati
# attesi con il loro voto (1 utile, 2 molto utile, 3 la risposta giusta):
#   { url = \"https://…\", grade = 3 }       una pagina precisa
#   { prefix = \"https://…/\", grade = 2 }   le pagine il cui indirizzo comincia così
#   { host = \"esempio.it\", grade = 1 }     tutte le pagine del sito (e dei sottodomini)
# http/https, «www.» e la barra finale non contano. Una ricerca senza risultati
# attesi dice che nell'indice non c'è una buona risposta: si guarda che il
# motore non ne inventi, ma non entra nelle medie.
# Salvando dall'amministrazione il file si riscrive: i commenti fuori dal
# campo notes non restano.
";

/// Il testo del file, nella forma che si legge e si modifica bene a mano.
pub fn to_toml(queries: &[Query]) -> String {
    let mut s = String::from(HEADER);
    for q in queries {
        s.push_str(&format!("\n[[query]]\ntext = {}\nlang = {}\nkind = {}\n", quoted(&q.text), quoted(&q.lang), quoted(q.kind.key())));
        if !q.notes.is_empty() {
            s.push_str(&format!("notes = {}\n", quoted(&q.notes)));
        }
        if q.expected.is_empty() {
            s.push_str("expected = []\n");
            continue;
        }
        s.push_str("expected = [\n");
        for e in &q.expected {
            s.push_str(&format!("  {{ {} = {}, grade = {} }},\n", e.kind.key(), quoted(&e.value), e.grade));
        }
        s.push_str("]\n");
    }
    s
}

pub fn path(data: &Path) -> PathBuf {
    data.join(FILE)
}

/// Le ricerche del file nella cartella dei dati, o quelle di partenza se manca.
pub fn load(data: &Path) -> Result<Vec<Query>> {
    let p = path(data);
    match std::fs::read_to_string(&p) {
        Ok(text) => parse(&text).with_context(|| format!("errore in {}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => parse(SEED).context("insieme di partenza non valido"),
        Err(e) => Err(e).with_context(|| format!("lettura di {}", p.display())),
    }
}

/// Copia l'insieme di partenza nella cartella dei dati, se il file manca.
pub fn ensure(data: &Path) -> Result<()> {
    let p = path(data);
    if !p.exists() {
        std::fs::create_dir_all(data)?;
        write_atomic(&p, SEED)?;
    }
    Ok(())
}

/// Scrive le ricerche (file temporaneo e poi rinomina: chi legge vede il file
/// vecchio o quello nuovo, mai uno a metà).
pub fn save(data: &Path, queries: &[Query]) -> Result<()> {
    for q in queries {
        check(q)?;
    }
    let text = to_toml(queries);
    parse(&text).context("file delle valutazioni non valido")?;
    write_atomic(&path(data), &text)
}

fn write_atomic(p: &Path, text: &str) -> Result<()> {
    let tmp = p.with_extension("toml.tmp");
    std::fs::write(&tmp, text).with_context(|| format!("scrittura di {}", tmp.display()))?;
    std::fs::rename(&tmp, p).with_context(|| format!("scrittura di {}", p.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insieme_di_partenza_valido() {
        let qs = parse(SEED).unwrap();
        assert!(qs.len() >= 90, "{} ricerche", qs.len());
        assert!(qs.iter().any(|q| q.expected.is_empty()), "manca una ricerca senza risposta");
        assert!(qs.iter().any(|q| q.lang != "it"));
        // Scritto e riletto resta uguale.
        assert_eq!(parse(&to_toml(&qs)).unwrap(), qs);
    }

    #[test]
    fn formato_ed_errori() {
        let t = r#"
[[query]]
text = "  comune di  cagliari "
lang = "IT"
kind = "nav"
expected = [ { host = "comune.cagliari.it", grade = 3 }, { url = "https://x.it/\"a\"", grade = 1 } ]

[[query]]
text = "senza risposta"
lang = "en"
"#;
        let qs = parse(t).unwrap();
        assert_eq!(qs[0].text, "comune di  cagliari");
        assert_eq!(qs[0].id(), "it:comune di cagliari");
        assert_eq!(qs[0].kind, QueryKind::Nav);
        assert_eq!(qs[0].expected[0].kind, Kind::Host);
        assert_eq!(qs[1].kind, QueryKind::Info);
        assert!(qs[1].expected.is_empty());
        assert_eq!(parse(&to_toml(&qs)).unwrap(), qs);
        let bad = |s: &str| parse(s).is_err();
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"it\"\nexpected = [ { host = \"a.it\", url = \"b\", grade = 1 } ]"));
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"it\"\nexpected = [ { host = \"a.it\", grade = 4 } ]"));
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"italiano\""));
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"it\"\nkind = \"boh\""));
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"it\"\n[[query]]\ntext = \"A\"\nlang = \"it\""));
        assert!(bad("[[query]]\ntext = \"a\"\nlang = \"it\"\nvoto = 1"));
    }

    #[test]
    fn salvataggio_atomico() {
        let dir = std::env::temp_dir().join(format!("scandaglio-valutazione-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load(&dir).unwrap(), parse(SEED).unwrap());
        ensure(&dir).unwrap();
        assert!(path(&dir).exists());
        let q = Query { text: "prova".into(), lang: "it".into(), kind: QueryKind::Info, notes: "n".into(), expected: vec![] };
        save(&dir, std::slice::from_ref(&q)).unwrap();
        assert_eq!(load(&dir).unwrap(), vec![q]);
        assert!(!dir.join("valutazione.toml.tmp").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
