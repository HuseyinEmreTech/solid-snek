#!/bin/sh
# Solid Snek'i yalnızca bu kullanıcıya kurar; güncellemek için yeniden çalıştırılır.
# Sürücü ve ışık servisi ayrıca kurulu olmalıdır.
set -eu
cd "$(dirname "$0")"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
bin="$HOME/.local/bin"

cargo build --release --locked
install -Dm755 target/release/solid-snek "$bin/solid-snek"
install -Dm644 assets/solid-snek.svg "$data/icons/hicolor/scalable/apps/solid-snek.svg"
install -Dm644 assets/solid-snek.desktop "$data/applications/solid-snek.desktop"
# Menü, oturumun PATH'inde ~/.local/bin olmasa da uygulamayı bulsun.
sed -i "s|^Exec=.*|Exec=\"$bin/solid-snek\"|" "$data/applications/solid-snek.desktop"
update-desktop-database "$data/applications" 2>/dev/null || true
echo "Kuruldu: $bin/solid-snek"
