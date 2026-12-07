// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! SafeSearch: adult sites according to the UT1 list (data/liste/adult.txt,
//! downloaded with `scandaglio lists`). The list has millions of lines: it is
//! scanned only once, matching it against the sites in the index.

use crate::urlnorm;
use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub const LIST: &str = "liste/adult.txt";

/// The sites in `hosts` (or one of their parent domains) that are in the list.
pub(crate) fn adult_hosts(data: &Path, hosts: &HashSet<String>) -> HashSet<String> {
    let Ok(f) = std::fs::File::open(data.join(LIST)) else { return HashSet::new() };
    let suffixes: HashSet<String> = hosts
        .iter()
        .flat_map(|h| urlnorm::host_suffixes(h.split(':').next().unwrap_or(h)))
        .collect();
    let mut found: HashSet<String> = HashSet::new();
    for line in BufReader::new(f).lines().map_while(Result::ok) {
        let d = line.trim().trim_start_matches("www.").to_ascii_lowercase();
        if suffixes.contains(&d) {
            found.insert(d);
        }
    }
    hosts
        .iter()
        .filter(|h| urlnorm::host_suffixes(h.split(':').next().unwrap_or(h)).iter().any(|s| found.contains(s)))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_against_the_list() {
        let dir = std::env::temp_dir().join(format!("scandaglio-safe-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("liste")).unwrap();
        std::fs::write(dir.join(LIST), "vietato.example\naltro.example\n").unwrap();
        let hosts: HashSet<String> = ["www.vietato.example", "pulito.example", "sub.altro.example"].iter().map(|s| s.to_string()).collect();
        let a = adult_hosts(&dir, &hosts);
        assert!(a.contains("www.vietato.example") && a.contains("sub.altro.example") && !a.contains("pulito.example"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
