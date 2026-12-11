#!/usr/bin/env bash
set -euo pipefail

target="${1:?Pass the Cargo target}"
artifact="${2:?Pass the artifact name}"
binary="target/$target/release/maccanvas"
notices="${MACCANVAS_NOTICES:?Set the path to the third-party notices for this target}"
version="$("$binary" --version | sed -n 's/^MacCanvas \([0-9][0-9.]*\)$/\1/p')"
test -n "$version"
if [[ -n "${RELEASE_TAG:-}" && "$RELEASE_TAG" != "v$version" ]]; then
    echo "Tag $RELEASE_TAG does not match Cargo version $version" >&2
    exit 1
fi

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p dist-upload

case "$target" in
    *-apple-darwin)
        app="$stage/MacCanvas.app"
        mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
        install -m 755 "$binary" "$app/Contents/MacOS/maccanvas"
        install -m 644 LICENSE "$app/Contents/Resources/LICENSE"
        install -m 644 "$notices" "$app/Contents/Resources/THIRD_PARTY_NOTICES.txt"
        cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>maccanvas</string>
    <key>CFBundleIdentifier</key><string>io.github.false00.maccanvas</string>
    <key>CFBundleName</key><string>MacCanvas</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>12.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
        plutil -lint "$app/Contents/Info.plist"
        codesign --force --sign - "$app"
        codesign --verify --strict "$app"
        "$app/Contents/MacOS/maccanvas" --version
        ditto -c -k --keepParent "$app" "dist-upload/$artifact.zip"
        ;;
    *-linux-gnu)
        mkdir "$stage/MacCanvas"
        install -m 755 "$binary" "$stage/MacCanvas/maccanvas"
        install -m 644 LICENSE "$stage/MacCanvas/LICENSE"
        install -m 644 "$notices" "$stage/MacCanvas/THIRD_PARTY_NOTICES.txt"
        tar -C "$stage" -czf "dist-upload/$artifact.tar.gz" MacCanvas
        ;;
    *)
        echo "Unsupported portable build target $target" >&2
        exit 1
        ;;
esac
