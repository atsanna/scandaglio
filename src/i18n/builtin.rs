// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Catalogs embedded in the executable: (language, TOML text).

pub const FILES: &[(&str, &str)] = &[
    ("it", include_str!("it/common.toml")),
    ("it", include_str!("it/web.toml")),
    ("it", include_str!("it/admin.toml")),
    ("en", include_str!("en/common.toml")),
    ("en", include_str!("en/web.toml")),
    ("en", include_str!("en/admin.toml")),
    ("fr", include_str!("fr/common.toml")),
    ("fr", include_str!("fr/web.toml")),
    ("fr", include_str!("fr/admin.toml")),
    ("de", include_str!("de/common.toml")),
    ("de", include_str!("de/web.toml")),
    ("de", include_str!("de/admin.toml")),
    ("es", include_str!("es/common.toml")),
    ("es", include_str!("es/web.toml")),
    ("es", include_str!("es/admin.toml")),
    ("pt", include_str!("pt/common.toml")),
    ("pt", include_str!("pt/web.toml")),
    ("pt", include_str!("pt/admin.toml")),
];
