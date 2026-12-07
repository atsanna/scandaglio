#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Antonio Sanna
# Prepares dist/: the executable with the configuration, seeds and data next to it.
# Can be run again after every code change: it updates only the executable;
# existing configuration, seeds and data stay as they are.
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
mkdir -p dist
cp target/release/scandaglio dist/scandaglio.new
mv dist/scandaglio.new dist/scandaglio
# NVIDIA GPU variant, only if the CUDA Toolkit (nvcc) is installed.
if command -v nvcc >/dev/null 2>&1; then
    echo "CUDA Toolkit found: building scandaglio-cuda too"
    cargo build --release --features cuda --target-dir target/cuda
    cp target/cuda/release/scandaglio dist/scandaglio-cuda.new
    mv dist/scandaglio-cuda.new dist/scandaglio-cuda
else
    echo "CUDA Toolkit not found: CPU version only (see the README, GPU section)"
fi
dist/scandaglio init
echo
echo "Ready. From dist/:"
echo "  ./scandaglio crawl && ./scandaglio index && ./scandaglio serve"
