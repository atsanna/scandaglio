# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
# Immagine di Scandaglio per docker compose: solo il sistema, l'eseguibile e i dati
# stanno in dist/ montata in /app. Base CUDA runtime perché i vettori semantici
# (scandaglio-cuda) usino la scheda grafica quando il container la riceve; GDAL
# per le immagini satellitari delle mappe.
FROM nvidia/cuda:12.6.3-runtime-ubuntu24.04
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates tzdata gdal-bin \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /app
ENV TZ=Europe/Rome
EXPOSE 8077 8078
