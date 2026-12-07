#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
# Container start: on first start creates in /app the configuration
# (scandaglio.toml, seeds.txt) and the one for the containers
# (scandaglio.docker.toml, with docker/prepara.py), then starts Scandaglio with
# the given arguments (serve, admin, password, crawl…). The executable is
# SCANDAGLIO_BIN: the image's own, or ./scandaglio from dist/ with the GPU image.
set -eu
cd /app
BIN="${SCANDAGLIO_BIN:-scandaglio}"
# A ./dist missing on the host is created by Docker as root: say so instead of waiting.
if [ ! -f scandaglio.docker.toml ] && [ ! -w /app ]; then
    echo "error: ./dist (mounted on /app) is not writable by user $(id -u):$(id -g)." >&2
    echo "Create it before starting, as the user that runs Docker:  mkdir -p dist" >&2
    echo "or give it to that user:  sudo chown -R $(id -u):$(id -g) dist" >&2
    exit 1
fi
if [ ! -f scandaglio.docker.toml ]; then
    # Two containers start together: only one of them creates the configuration.
    if mkdir .prepara.lock 2>/dev/null; then
        trap 'rmdir /app/.prepara.lock 2>/dev/null || true' EXIT
        [ -f scandaglio.toml ] || "$BIN" init --dir /app
        SCANDAGLIO_DIST=/app python3 /opt/scandaglio/prepara.py
        rmdir .prepara.lock
        trap - EXIT
    else
        i=0
        while [ ! -f scandaglio.docker.toml ] && [ $i -lt 120 ]; do sleep 1; i=$((i + 1)); done
    fi
fi
exec "$BIN" --config scandaglio.docker.toml "$@"
