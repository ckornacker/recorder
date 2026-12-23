#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
case "${1:-}" in
    pack|install) ;;
    *) echo "Usage: $0 pack|install" >&2; exit 2 ;;
esac
uuid=meeting-recorder@ckornacker.github.io
mkdir -p target
glib-compile-schemas --strict --dry-run gnome-extension/schemas
gnome-extensions pack --force --out-dir=target --extra-source=recorder.js --extra-source=settings.js --extra-source=../LICENSE gnome-extension
archive=target/$uuid.shell-extension.zip
echo "Packed $archive"
if [ "$1" = install ]; then
    cargo build --locked --release
    install -Dm755 target/release/recorder "$HOME/.local/lib/meeting-recorder/recorder"
    gnome-extensions install --force "$archive"
    echo "Log out and back in, then run: gnome-extensions enable $uuid"
fi
