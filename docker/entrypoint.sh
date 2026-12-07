#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
# Avvio dei container: al primo avvio crea in /app la configurazione
# (scandaglio.toml, seeds.txt) e quella per i container (scandaglio.docker.toml,
# con docker/prepara.py), poi avvia Scandaglio con gli argomenti dati
# (serve, admin, password, crawl…). L'eseguibile è SCANDAGLIO_BIN: quello
# dell'immagine, o ./scandaglio di dist/ con l'immagine della scheda grafica.
set -eu
cd /app
BIN="${SCANDAGLIO_BIN:-scandaglio}"
if [ ! -f scandaglio.docker.toml ]; then
    # Due container partono insieme: la configurazione la crea uno solo.
    if mkdir .prepara.lock 2>/dev/null; then
        trap 'rmdir /app/.prepara.lock 2>/dev/null || true' EXIT
        [ -f scandaglio.toml ] || "$BIN" init --cartella /app
        SCANDAGLIO_DIST=/app python3 /opt/scandaglio/prepara.py
        rmdir .prepara.lock
        trap - EXIT
    else
        i=0
        while [ ! -f scandaglio.docker.toml ] && [ $i -lt 120 ]; do sleep 1; i=$((i + 1)); done
    fi
fi
exec "$BIN" --config scandaglio.docker.toml "$@"
