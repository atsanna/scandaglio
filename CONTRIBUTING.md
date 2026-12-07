# Contributing to Scandaglio

Thanks for your interest! Scandaglio is a personal, non-commercial project:
bug reports, fixes and proposals are welcome, in English or Italian.

## How to propose a change

1. Open an issue to discuss it first, unless the change is small.
2. Work on your own branch and keep each change limited to one topic.
3. Before proposing it:
   - `cargo build --release` with no warnings;
   - `cargo test --release` all green (the tests include a check that the help
     texts of the Configuration page match the comments in `scandaglio.toml`);
     GitHub Actions runs the tests and `cargo audit` on every push and pull
     request (`.github/workflows/`);
   - `cargo audit` with no vulnerabilities (the exceptions, each with its
     reason, are in `.cargo/audit.toml`).
4. Describe what changes and why, and how you tested it.

## Project rules

- **License.** Every contribution is released under GNU AGPL-3.0-or-later, the
  project license. New files start with
  `SPDX-License-Identifier: AGPL-3.0-or-later` and the copyright line.
- **Configurable, and off if heavy.** Every option lives in `scandaglio.toml`
  with a comment that explains it and can be changed from the administration;
  heavy features (models, large downloads, long computations) are off by
  default and documented in the README for whoever installs.
- **Six languages.** Interface strings go in the catalogues
  `src/i18n/<language>/` for all six languages (it, en, fr, de, es, pt).
- **Privacy.** Public pages load no external resources and do not track
  searchers; personal data does not end up in the logs.
- **Polite crawler.** The crawler respects robots.txt, `Crawl-delay` and the
  sites' rules; no change may get around them.
- **Third-party data and models.** They are not added to the repository: they
  are downloaded when used from the original sources, with license and
  attribution in [THIRD-PARTY.md](THIRD-PARTY.md).
- **Style.** Code comments and messages are in Italian, clear and short;
  explicit names.

## Reporting a vulnerability

Do not open a public issue: see [SECURITY.md](SECURITY.md).
