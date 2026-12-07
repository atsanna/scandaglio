# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
# Scandaglio image for docker compose, with nothing to install on the
# computer: the first stage builds the executable, the second keeps only that
# and the system. Configuration and data live in dist/, mounted on /app; on
# first start entrypoint.sh creates the configuration. For an NVIDIA GPU see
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
