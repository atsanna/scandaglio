# Contribuire a Scandaglio

Grazie dell'interesse! Scandaglio è un progetto personale e non commerciale:
segnalazioni, correzioni e proposte sono benvenute.

> **In English.** Issues and pull requests are welcome in English too. Code
> comments and documentation are in Italian; the interface strings exist in six
> languages (it, en, fr, de, es, pt). By contributing you agree that your work is
> released under the project license, GNU AGPL-3.0-or-later.

## Come proporre una modifica

1. Apri una segnalazione per discuterne, se la modifica non è piccola.
2. Lavora su un ramo tuo e tieni ogni modifica circoscritta a un argomento.
3. Prima di proporla:
   - `cargo build --release` senza avvisi;
   - `cargo test --release` tutto verde (tra i test c'è anche il controllo che gli
     aiuti della Configurazione siano uguali ai commenti di `scandaglio.toml`);
   - `cargo audit` senza vulnerabilità (le eccezioni, ciascuna col suo motivo,
     sono in `.cargo/audit.toml`).
4. Descrivi cosa cambia e perché, e come l'hai provata.

## Regole del progetto

- **Licenza.** Ogni contributo è rilasciato sotto GNU AGPL-3.0-or-later, la
  licenza del progetto. I file nuovi cominciano con
  `SPDX-License-Identifier: AGPL-3.0-or-later` e la riga del copyright.
- **Configurabile e spento se pesante.** Ogni opzione sta in `scandaglio.toml`
  con un commento che la spiega ed è modificabile dall'amministrazione; le
  funzioni pesanti (modelli, grandi scaricamenti, calcoli lunghi) sono spente di
  serie e documentate nel README per chi installa.
- **Sei lingue.** I testi dell'interfaccia vanno nei cataloghi
  `src/i18n/<lingua>/` per tutte e sei le lingue.
- **Privacy.** Le pagine pubbliche non caricano risorse esterne e non tracciano
  chi cerca; i dati personali non finiscono nei registri.
- **Crawler educato.** Il crawler rispetta robots.txt, `Crawl-delay` e le regole
  dei siti; nessuna modifica deve aggirarle.
- **Dati e modelli di terzi.** Non si aggiungono al repository: si scaricano
  all'uso dalle fonti originali, con licenza e attribuzione in
  [THIRD-PARTY.md](THIRD-PARTY.md).
- **Stile.** Commenti e messaggi in italiano, chiari e brevi; nomi espliciti.

## Segnalare una vulnerabilità

Non aprire una segnalazione pubblica: vedi [SECURITY.md](SECURITY.md).
