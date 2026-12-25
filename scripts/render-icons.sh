#!/usr/bin/env bash
# Regenera os PNGs embutidos a partir dos SVGs-fonte, em alta resolucao
# (512x512), para nao pixelar em HiDPI nem na grade (icone 48 logical,
# ate ~192 device px em escala 4x). Os SVGs do Win11-icon-theme usam
# viewBox 16.933 (escala 64) — o rsvg-convert respeita o viewBox.
# Uso: scripts/render-icons.sh [tamanho]
set -euo pipefail
SIZE="${1:-512}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ASSETS="$ROOT/apps/tasmafile/assets"
PNGS="$ASSETS/png"
mkdir -p "$PNGS"
command -v rsvg-convert >/dev/null || { echo "rsvg-convert nao encontrado" >&2; exit 1; }

# 1 SVG -> 1 PNG para todo icone de item (exceto moldura monocromatica).
for svg in "$ASSETS"/*.svg; do
  base="$(basename "$svg" .svg)"
  case "$base" in
    chevron-left|chevron-right|chevron-up|grid-icon|list-icon|menu|plus|search) continue ;;
  esac
  rsvg-convert -w "$SIZE" -h "$SIZE" -o "$PNGS/$base.png" "$svg"
done

# app-icon.png nao tem SVG em assets/: usa o icone 512 do Flatpak
# (mesma arte; assim o "Sobre" tambem fica nitido em HiDPI).
if [ -f "$ROOT/flatpak/icon-512.png" ]; then
  cp "$ROOT/flatpak/icon-512.png" "$PNGS/app-icon.png"
fi
echo "icones renderizados em ${SIZE}x${SIZE}: $PNGS"
