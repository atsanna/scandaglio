#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
# Prepara dist/: l'eseguibile con accanto configurazione, semi e dati.
# Si può rilanciare dopo ogni modifica al codice: aggiorna solo l'eseguibile,
# configurazione, semi e dati già presenti restano come sono.
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
mkdir -p dist
cp target/release/scandaglio dist/scandaglio.new
mv dist/scandaglio.new dist/scandaglio
# Variante con scheda grafica NVIDIA, solo se c'è il CUDA Toolkit (nvcc).
if command -v nvcc >/dev/null 2>&1; then
    echo "CUDA Toolkit trovato: compilo anche scandaglio-cuda"
    cargo build --release --features cuda --target-dir target/cuda
    cp target/cuda/release/scandaglio dist/scandaglio-cuda.new
    mv dist/scandaglio-cuda.new dist/scandaglio-cuda
else
    echo "CUDA Toolkit non trovato: solo la versione per processore (vedi README, Scheda grafica)"
fi
dist/scandaglio init
echo
echo "Pronto. Da dist/:"
echo "  ./scandaglio crawl && ./scandaglio index && ./scandaglio serve"
