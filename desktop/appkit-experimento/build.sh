#!/usr/bin/env bash
# Build the macOS shell with the toolchain that ships with Xcode; no Xcode project, no package
# manager and no downloaded dependency, which is the point of a small native window.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
target="${TARGET:-arm64-apple-macos13.0}"
out="$here/build/CampusUSCAcceso"
mkdir -p "$here/build"
swiftc -O -whole-module-optimization -target "$target" \
  -o "$out" "$here"/Sources/*.swift -framework AppKit
echo "$out"
