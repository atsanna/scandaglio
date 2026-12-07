// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Images tab and thumbnails: the images of the pages found whose alt text
//! contains the searched words (and, if enabled, those found by content:
//! visual.rs); the source address of an image is taken only from the index
//! (never from an arbitrary address).

use super::Engine;
use crate::parse::Image;
use serde::Serialize;
use tantivy::schema::Value;
use tantivy::TantivyDocument;

#[derive(Serialize, Clone, Debug)]
pub struct ImageHit {
    /// For the thumbnail: /img?d={doc}&k={k}, with k the position among the
    /// page's images ("0", "1"…) or "og" for the preview image.
    pub doc: u64,
    pub k: String,
    pub alt: String,
    pub page_url: String,
    pub page_title: String,
    pub host: String,
    /// Image address without parameters: the same photo appears only once.
    #[serde(skip)]
    pub(crate) key: String,
}

/// Key of an image to detect duplicates: the address without parameters.
pub(crate) fn dedup_key(url: &str) -> String {
    url.split('?').next().unwrap_or(url).to_string()
}

/// A caption that says something: not empty, not generic ("Image", "foto",
/// "logo"…) and not the file name.
fn descriptive(alt: &str) -> bool {
    const GENERIC: [&str; 14] = ["image", "img", "immagine", "foto", "photo", "picture", "pic", "logo", "icon", "icona", "banner", "thumbnail", "untitled", "senza titolo"];
    let a = alt.trim().to_lowercase();
    let a = a.trim_matches(|c: char| !c.is_alphanumeric());
    if a.chars().count() < 4 || GENERIC.iter().any(|g| a == *g || a.starts_with(&format!("{g} ")) && a.split_whitespace().count() <= 2) {
        return false;
    }
    // File names ("IMG_2034.jpg", "dsc0001").
    let file = [".jpg", ".jpeg", ".png", ".webp", ".gif"].iter().any(|e| a.ends_with(e)) || a.starts_with("img_") || a.starts_with("dsc");
    !file
}

impl Engine {
    pub(crate) fn images_of(&self, d: &TantivyDocument) -> Vec<Image> {
        d.get_first(self.f.images).and_then(|v| v.as_str()).and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
    }

    /// The images of the pages found that match the query: first those with all
    /// the words in the caption, then those of pages that are about exactly that
    /// (all the words in the title), in page order. A caption with a single word
    /// is not enough: "arto inferiore" (lower limb) is not an image of Nocera Inferiore.
    pub(crate) fn image_hits(&self, words: &[String], docs: &[&TantivyDocument]) -> Vec<ImageHit> {
        let terms: Vec<String> = words.iter().flat_map(|w| self.tokens(w)).collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let max = crate::config::current().search.max_images;
        // Images of a page about the topic but without the words in the caption: a few per page.
        const PER_PAGE: usize = 6;
        let mut by_alt = Vec::new();
        let mut by_page = Vec::new();
        // The same photo used by several pages appears only once.
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for d in docs {
            let get = |f| d.get_first(f).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let id = d.get_first(self.f.id).and_then(|v| v.as_u64()).unwrap_or(0);
            let title_toks = self.tokens(&get(self.f.title));
            // Page about the topic: all the words in the title, and a short title
            // ("Nocera Inferiore - Wikipedia"), not a list of towns or news.
            let about = terms.iter().all(|t| title_toks.contains(t)) && title_toks.len() <= terms.len() + 5;
            let mut from_page = 0;
            for (n, img) in self.images_of(d).into_iter().enumerate() {
                let alt_toks = self.tokens(&img.alt);
                let all_in_alt = terms.iter().all(|t| alt_toks.contains(t));
                let hit = |img: Image| ImageHit { doc: id, k: n.to_string(), alt: img.alt, page_url: get(self.f.url), page_title: get(self.f.title), host: get(self.f.host), key: dedup_key(&img.url) };
                if all_in_alt {
                    if seen.insert(dedup_key(&img.url)) {
                        by_alt.push(hit(img));
                    }
                } else if about && from_page < PER_PAGE && descriptive(&img.alt) && seen.insert(dedup_key(&img.url)) {
                    from_page += 1;
                    by_page.push(hit(img));
                }
            }
            if by_alt.len() >= max {
                break;
            }
        }
        by_alt.extend(by_page);
        by_alt.truncate(max);
        by_alt
    }

    /// Source address of an image in the index: "og" preview, "v" video, number = n-th image.
    pub fn image_source(&self, id: u64, key: &str) -> Option<String> {
        let searcher = self.reader.searcher();
        let (_, d) = self.find(&searcher, id).ok()??;
        let url = match key {
            "og" => d.get_first(self.f.og_image).and_then(|v| v.as_str()).map(String::from),
            "v" => self.rich_of(&d).and_then(|r| r.video_thumb),
            n => self.images_of(&d).into_iter().nth(n.parse().ok()?).map(|i| i.url),
        }?;
        // Also images of Kiwix packages, served from the ZIM file (/offline/…).
        (url.starts_with("http://") || url.starts_with("https://") || url.starts_with("/offline/")).then_some(url)
    }

    /// Thumbnail of the page with this id, if it has an image (for the AI overview sources).
    pub fn thumb_of(&self, id: u64) -> Option<String> {
        let searcher = self.reader.searcher();
        let (_, d) = self.find(&searcher, id).ok()??;
        self.thumb_path(&d, id)
    }

    /// Thumbnail path for news and video results, if there is an image.
    pub(crate) fn thumb_path(&self, d: &TantivyDocument, id: u64) -> Option<String> {
        if self.rich_of(d).is_some_and(|r| r.video_thumb.is_some()) {
            return Some(format!("/img?d={id}&k=v"));
        }
        let og = d.get_first(self.f.og_image).and_then(|v| v.as_str()).unwrap_or("");
        (!og.is_empty()).then(|| format!("/img?d={id}&k=og"))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn captions_that_say_something() {
        assert!(super::descriptive("Il duomo di Nocera Inferiore"));
        assert!(super::descriptive("Tramonto sul Brenta"));
        for g in ["Image", "foto", "Logo", "IMG_2034.jpg", "dsc0001", "", "  ", "image 3"] {
            assert!(!super::descriptive(g), "{g}");
        }
    }
}
