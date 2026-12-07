// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Non-HTML documents: PDF, Word (DOCX) and OpenDocument (ODT). Their text and
//! title are extracted; the rest (language, description) as for pages.

use super::extract::collapse;
use super::{Parsed, Rich};
use crate::text::langid;
use std::io::Read;
use url::Url;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DocKind {
    Pdf,
    Docx,
    Odt,
}

impl DocKind {
    pub fn ext(self) -> &'static str {
        match self {
            DocKind::Pdf => "pdf",
            DocKind::Docx => "docx",
            DocKind::Odt => "odt",
        }
    }
}

/// Recognises a document from the type declared by the server or from the extension.
pub fn kind_of(content_type: &str, url: &Url) -> Option<DocKind> {
    let ct = content_type.to_ascii_lowercase();
    let path = url.path().to_ascii_lowercase();
    if ct.contains("application/pdf") || path.ends_with(".pdf") {
        Some(DocKind::Pdf)
    } else if ct.contains("wordprocessingml") || path.ends_with(".docx") {
        Some(DocKind::Docx)
    } else if ct.contains("opendocument.text") || path.ends_with(".odt") {
        Some(DocKind::Odt)
    } else {
        None
    }
}

/// Text of an XML file inside a ZIP (DOCX, ODT), with a line break at the end of each paragraph.
fn zip_xml_text(bytes: &[u8], file: &str, para_end: &str) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let mut xml = String::new();
    zip.by_name(file).ok()?.take(20 * 1024 * 1024).read_to_string(&mut xml).ok()?;
    let xml = xml.replace(para_end, &format!("{para_end}\n"));
    let mut out = String::with_capacity(xml.len() / 3);
    let mut inside = false;
    for c in xml.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    Some(out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'"))
}

/// Title from the metadata of a DOCX/ODT (dc:title).
fn zip_title(bytes: &[u8], file: &str) -> Option<String> {
    let text = zip_xml_text(bytes, file, "</dc:title>")?;
    let t = collapse(text.lines().next().unwrap_or(""));
    (!t.is_empty()).then_some(t)
}

fn pdf_text(bytes: &[u8]) -> Option<String> {
    let owned = bytes.to_vec();
    // Some malformed PDFs make the extractor panic: it is isolated.
    std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem(&owned).ok()).ok().flatten()
}

pub fn parse_document(bytes: &[u8], kind: DocKind, url: &Url) -> Option<Parsed> {
    let (raw, meta_title) = match kind {
        DocKind::Pdf => (pdf_text(bytes)?, None),
        DocKind::Docx => (zip_xml_text(bytes, "word/document.xml", "</w:p>")?, zip_title(bytes, "docProps/core.xml")),
        DocKind::Odt => (zip_xml_text(bytes, "content.xml", "</text:p>")?, zip_title(bytes, "meta.xml")),
    };
    let lines: Vec<String> = raw.lines().map(collapse).filter(|l| !l.is_empty()).collect();
    let body: String = lines.join("\n").chars().take(100_000).collect();
    if body.chars().count() < 30 {
        return None;
    }
    let file_name = url.path_segments().and_then(|mut s| s.next_back().map(String::from)).unwrap_or_default();
    let title = meta_title
        .or_else(|| lines.iter().find(|l| (8..=150).contains(&l.chars().count())).cloned())
        .unwrap_or(file_name);
    let lang = langid::detect(&body.chars().take(5000).collect::<String>()).map(|g| g.lang).unwrap_or_default();
    Some(Parsed {
        description: body.chars().take(240).collect(),
        title: title.chars().take(200).collect(),
        headings: String::new(),
        body,
        lang,
        links: vec![],
        noindex: false,
        nofollow: true,
        canonical: None,
        published: None,
        rich: Rich::default(),
        images: vec![],
        og_image: None,
        refresh: None,
        feeds: vec![],
        filetype: Some(kind.ext().to_string()),
        resources: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn recognises_and_reads_an_odt() {
        let u = Url::parse("https://esempio.it/relazione.pdf").unwrap();
        assert_eq!(kind_of("", &u), Some(DocKind::Pdf));
        assert_eq!(kind_of("application/vnd.oasis.opendocument.text", &Url::parse("https://a.it/x").unwrap()), Some(DocKind::Odt));
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("content.xml", opts).unwrap();
            z.write_all(b"<office:text><text:p>Relazione annuale sul traffico ferroviario regionale.</text:p><text:p>Secondo paragrafo &amp; dati.</text:p></office:text>").unwrap();
            z.start_file("meta.xml", opts).unwrap();
            z.write_all(b"<office:meta><dc:title>Relazione 2026</dc:title></office:meta>").unwrap();
            z.finish().unwrap();
        }
        let p = parse_document(buf.get_ref(), DocKind::Odt, &Url::parse("https://a.it/r.odt").unwrap()).unwrap();
        assert_eq!(p.title, "Relazione 2026");
        assert!(p.body.contains("Secondo paragrafo & dati."));
        assert_eq!(p.filetype.as_deref(), Some("odt"));
    }
}
