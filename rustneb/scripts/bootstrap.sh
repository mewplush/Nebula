#!/bin/sh
# Bootstrap do nebforge (Stage 8.6): S0 -> S1 -> S2 -> S3, ponto fixo S2==S3.
# Uso: sh scripts/bootstrap.sh [caminho-do-neb]
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
NEB=${1:-"$ROOT/target/release/neb"}
[ -x "$NEB" ] || { echo "neb nao encontrado em $NEB (rode: cargo build --release)"; exit 1; }

TMP=$(mktemp -d)
S1="$TMP/s1"; S2="$TMP/s2"; S3="$TMP/s3"
PROG="nebforge/runprog.neb"

cd "$ROOT"
echo "S1: S0 constroi o nebforge..."
"$NEB" run nebforge/runprog.neb -- "$PROG" --build-vm --stub "$NEB" -o "$S1"
echo "S2: S1 constroi o nebforge..."
"$NEB" run nebforge/runprog.neb -- "$PROG" --build-vm --stub "$S1" -o "$S2"
echo "S3: S2 constroi o nebforge..."
"$S2" "$PROG" --build-vm --stub "$S2" -o "$S3"

if command -v sha256sum >/dev/null 2>&1; then
  H2=$(sha256sum "$S2" | cut -d' ' -f1)
  H3=$(sha256sum "$S3" | cut -d' ' -f1)
  echo "S2: $H2"
  echo "S3: $H3"
  [ "$H2" = "$H3" ] || { echo "PONTO FIXO FALHOU: S2 != S3"; exit 1; }
elif command -v shasum >/dev/null 2>&1; then
  H2=$(shasum -a 256 "$S2" | cut -d' ' -f1)
  H3=$(shasum -a 256 "$S3" | cut -d' ' -f1)
  echo "S2: $H2"
  echo "S3: $H3"
  [ "$H2" = "$H3" ] || { echo "PONTO FIXO FALHOU: S2 != S3"; exit 1; }
else
  cmp "$S2" "$S3" || { echo "PONTO FIXO FALHOU: S2 != S3"; exit 1; }
fi
echo "PONTO FIXO OK: S2 == S3"
echo "Artefatos em $TMP (s1, s2==s3)"
