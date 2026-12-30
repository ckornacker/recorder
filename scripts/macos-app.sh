#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
out=target/macos-app
scratch="$PWD/$out/swift"

case "${1:-}" in
    test)
        set -- --package-path macos-app --scratch-path "$scratch"
        developer=$(xcode-select -p)
        case "$developer" in
            */CommandLineTools)
                frameworks="$developer/Library/Developer/Frameworks"
                set -- "$@" -Xswiftc -F -Xswiftc "$frameworks" \
                    -Xswiftc -Xfrontend -Xswiftc -disable-cross-import-overlays \
                    -Xlinker -F -Xlinker "$frameworks" -Xlinker -rpath -Xlinker "$frameworks" \
                    -Xlinker -rpath -Xlinker "$developer/Library/Developer/usr/lib"
                ;;
        esac
        exec swift test "$@"
        ;;
    build|install) ;;
    *) echo "Usage: $0 test|build|install" >&2; exit 2 ;;
esac

build_app() {
    swift build --package-path macos-app --scratch-path "$scratch" -c release "$@"
}

cargo build --locked --release
build_app
bin=$(build_app --show-bin-path)

app="$out/Recorder.app"
contents="$app/Contents"
icons="$out/AppIcon.iconset"
mkdir -p "$contents/MacOS" "$contents/Helpers" "$contents/Resources" "$icons"
cp macos-app/Info.plist "$contents/"
cp "$bin/Recorder" "$contents/MacOS/"
cp "${CARGO_TARGET_DIR:-target}/release/recorder" "$contents/Helpers/"

sips -s format png macos-app/AppIcon.svg --out "$out/AppIcon.png" >/dev/null
for size in 16 32 128 256 512; do
    base="$icons/icon_${size}x$size"
    sips -Z "$size" "$out/AppIcon.png" --out "$base.png" >/dev/null
    sips -Z "$((size * 2))" "$out/AppIcon.png" --out "$base@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$contents/Resources/AppIcon.icns"
codesign --force --sign - "$contents/Helpers/recorder"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
echo "Built $app"

if [ "$1" = install ]; then
    mkdir -p "$HOME/Applications"
    rm -rf "$HOME/Applications/Recorder.app"
    cp -R "$app" "$HOME/Applications/"
    echo "Quit any running copy of Recorder before starting the new version."
    echo 'Start with: open "$HOME/Applications/Recorder.app"'
fi
