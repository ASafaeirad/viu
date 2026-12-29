#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "$0")"
data=${XDG_DATA_HOME:-"$HOME/.local/share"}
desktop=$(xdg-user-dir DESKTOP)
binary="$HOME/.local/bin/viu"
target=${CARGO_TARGET_DIR:-target}

cargo build --release --locked --target-dir "$target"
install -Dm755 "$target/release/viu" "$binary"
install -Dm644 icon.svg "$data/icons/hicolor/scalable/apps/viu.svg"
desktop-file-install --dir="$data/applications" \
    --set-key=Exec --set-value="\"$binary\" %f" viu.desktop
install -Dm755 "$data/applications/viu.desktop" "$desktop/viu.desktop"
update-desktop-database "$data/applications"

IFS=';' read -ra types <<< "$(sed -n 's/^MimeType=//p' viu.desktop)"
xdg-mime default viu.desktop "${types[@]}"
