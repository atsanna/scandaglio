// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! SafeSearch: siti per adulti secondo la lista UT1 (data/liste/adult.txt,
//! scaricata con `scandaglio liste`). La lista ha milioni di righe: la si
//! scorre una volta sola confrontandola con i siti dell'indice.

use crate::urlnorm;
use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub const LIST: &str = "liste/adult.txt";

/// I siti dell'elenco `hosts` (o un loro dominio superiore) presenti nella lista.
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
    fn confronto_con_la_lista() {
        let dir = std::env::temp_dir().join(format!("scandaglio-safe-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("liste")).unwrap();
        std::fs::write(dir.join(LIST), "vietato.example\naltro.example\n").unwrap();
        let hosts: HashSet<String> = ["www.vietato.example", "pulito.example", "sub.altro.example"].iter().map(|s| s.to_string()).collect();
        let a = adult_hosts(&dir, &hosts);
        assert!(a.contains("www.vietato.example") && a.contains("sub.altro.example") && !a.contains("pulito.example"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
