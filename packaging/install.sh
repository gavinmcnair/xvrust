#!/bin/sh
# Install xvrust for the current user: the program, its menu entry and icon.
# It does not change which program opens pictures by default.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
cargo install --locked --path "$here/../crates/xvr"
bin=${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}/bin/xvr
mkdir -p "$data/applications" "$data/icons/hicolor/48x48/apps"
sed "s|^Exec=xvr |Exec=\"$bin\" |" "$here/xvrust.desktop" >"$data/applications/xvrust.desktop"
cp "$here/xvrust.png" "$data/icons/hicolor/48x48/apps/xvrust.png"
if command -v update-desktop-database >/dev/null; then
    update-desktop-database "$data/applications"
fi
echo "Installed. To open pictures with it by default, choose it in your file manager."
