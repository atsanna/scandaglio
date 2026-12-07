#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
"""Creates dist/scandaglio.docker.toml, the configuration used by the containers,
as a copy of dist/scandaglio.toml with the addresses and the local model for
Docker. Does not touch an existing file (changes made from the administration
are kept); --forza recreates it from scratch."""
import os, re, shutil, sys

DIST = os.environ.get("SCANDAGLIO_DIST") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "dist")
SRC, DST = os.path.join(DIST, "scandaglio.toml"), os.path.join(DIST, "scandaglio.docker.toml")
URL = os.environ.get("SCANDAGLIO_URL", "http://localhost:8077")
MODEL = os.environ.get("OLLAMA_MODEL", "qwen3:4b-instruct")

# Administration under /admin behind Traefik (SCANDAGLIO_ADMIN_BASE), otherwise
# on its own port; AI overview on the local model only with Ollama (SCANDAGLIO_AI).
BASE = os.environ.get("SCANDAGLIO_ADMIN_BASE", "")
SET = {
    # Behind Traefik the searcher's IP arrives in X-Forwarded-For; without a proxy it is not trusted.
    "server": {"addr": '"0.0.0.0:8077"', "trust_proxy": "true" if os.environ.get("SCANDAGLIO_TRUST_PROXY") == "1" else "false"},
    "admin": {"addr": '"0.0.0.0:8078"', "allow_remote": "true", "base_path": f'"{BASE}"', "public_url": f'"{URL}"'},
}
if os.environ.get("SCANDAGLIO_AI") == "ollama":
    # The Anthropic key is not sent to the local model: set it again from the
    # administration if you switch back to provider = "anthropic".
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
    print(f"{DST} already exists: leaving it as it is (--forza to recreate it)")
    sys.exit(0)
text = open(SRC, encoding="utf-8").read() if os.path.exists(SRC) else ""
for section, keys in SET.items():
    for k, v in keys.items():
        text = put(text, section, k, v)
with open(DST, "w", encoding="utf-8") as f:
    f.write("# Container configuration (docker compose), created by docker/prepara.py.\n" + text)
os.chmod(DST, 0o600)
print(f"created {DST}")
