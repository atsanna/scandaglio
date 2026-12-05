#!/usr/bin/env bash
# Prepara dist/: l'eseguibile con accanto configurazione, semi e dati.
# Si può rilanciare dopo ogni modifica al codice: aggiorna solo l'eseguibile,
# configurazione, semi e dati già presenti restano come sono.
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
mkdir -p dist
cp target/release/scandaglio dist/scandaglio.new
mv dist/scandaglio.new dist/scandaglio
dist/scandaglio init
echo
echo "Pronto. Da dist/:"
echo "  ./scandaglio crawl && ./scandaglio index && ./scandaglio serve"
