# Immagine di Scandaglio per docker compose: solo il sistema, l'eseguibile e i dati
# stanno in dist/ montata in /app. Base CUDA runtime perché i vettori semantici
# (scandaglio-cuda) usino la scheda grafica quando il container la riceve.
FROM nvidia/cuda:12.6.3-runtime-ubuntu24.04
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates tzdata \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /app
ENV TZ=Europe/Rome
EXPOSE 8077 8078
