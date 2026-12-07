#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
"""Crea dist/scandaglio.docker.toml, la configurazione usata dai container, come
copia di dist/scandaglio.toml con gli indirizzi e il modello locale per Docker.
Non tocca un file già esistente (le modifiche fatte dall'amministrazione restano);
--forza lo rifà da capo."""
import os, re, shutil, sys

DIST = os.environ.get("SCANDAGLIO_DIST") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "dist")
SRC, DST = os.path.join(DIST, "scandaglio.toml"), os.path.join(DIST, "scandaglio.docker.toml")
URL = os.environ.get("SCANDAGLIO_URL", "http://localhost:8077")
MODEL = os.environ.get("OLLAMA_MODEL", "qwen3:4b-instruct")

# Amministrazione sotto /admin dietro Traefik (SCANDAGLIO_ADMIN_BASE), altrimenti
# sulla sua porta; panoramica AI sul modello locale solo con Ollama (SCANDAGLIO_AI).
BASE = os.environ.get("SCANDAGLIO_ADMIN_BASE", "")
SET = {
    # Dietro Traefik l'IP di chi cerca arriva in X-Forwarded-For; senza proxy non ci si fida.
    "server": {"addr": '"0.0.0.0:8077"', "trust_proxy": "true" if os.environ.get("SCANDAGLIO_TRUST_PROXY") == "1" else "false"},
    "admin": {"addr": '"0.0.0.0:8078"', "allow_remote": "true", "base_path": f'"{BASE}"', "public_url": f'"{URL}"'},
}
if os.environ.get("SCANDAGLIO_AI") == "ollama":
    # La chiave Anthropic non va al modello locale: si rimette dall'amministrazione
    # se si torna a provider = "anthropic".
    SET["ai"] = {"enabled": "true", "provider": '"openai"', "base_url": '"http://ollama:11434/v1"', "model": f'"{MODEL}"', "api_key": '""', "api_key_env": '""'}

def put(text, section, key, value):
    head = re.search(rf"^\[{section}\]\s*$", text, re.M)
    if not head:
        return text.rstrip("\n") + f"\n\n[{section}]\n{key} = {value}\n"
    end = re.search(r"^\[", text[head.end():], re.M)
    stop = head.end() + (end.start() if end else len(text) - head.end())
    body = text[head.end():stop]
    line = re.compile(rf"^{key}\s*=.*$", re.M)
    body = line.sub(f"{key} = {value}", body, 1) if line.search(body) else f"\n{key} = {value}" + body
    return text[:head.end()] + body + text[stop:]

if os.path.exists(DST) and "--forza" not in sys.argv:
    print(f"{DST} esiste già: lo lascio com'è (--forza per rifarlo)")
    sys.exit(0)
text = open(SRC, encoding="utf-8").read() if os.path.exists(SRC) else ""
for section, keys in SET.items():
    for k, v in keys.items():
        text = put(text, section, k, v)
with open(DST, "w", encoding="utf-8") as f:
    f.write("# Configurazione dei container (docker compose), creata da docker/prepara.py.\n" + text)
os.chmod(DST, 0o600)
print(f"creato {DST}")
