# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
# Immagine di Scandaglio per docker compose, senza nulla da installare sul
# computer: la prima fase compila l'eseguibile, la seconda tiene solo quello e
# il sistema. Configurazione e dati stanno in dist/, montata in /app; al primo
# avvio entrypoint.sh crea la configurazione. Con la scheda grafica NVIDIA vedi
# docker/Dockerfile.cuda.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY LICENSE scandaglio.toml seeds.txt valutazione.toml profili.toml ./
RUN cargo build --release --locked && cp target/release/scandaglio /usr/local/bin/scandaglio

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates tzdata gdal-bin python3 \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/scandaglio /usr/local/bin/scandaglio
COPY docker/entrypoint.sh docker/prepara.py /opt/scandaglio/
WORKDIR /app
EXPOSE 8077 8078
ENTRYPOINT ["/opt/scandaglio/entrypoint.sh"]
