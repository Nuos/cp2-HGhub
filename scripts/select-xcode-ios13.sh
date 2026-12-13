#!/usr/bin/env bash
set -euo pipefail
# Only for the iOS 13 branch. The standard Xcode 27 runner refuses this deployment target.
developer=/Applications/Xcode_16.4.app/Contents/Developer
test -x "$developer/usr/bin/xcodebuild"
echo "DEVELOPER_DIR=$developer" >> "${GITHUB_ENV:?Requires a GitHub Actions runner}"
export DEVELOPER_DIR="$developer"
xcodebuild -version | grep -E '^Xcode 16\.4$'
xcrun --sdk iphoneos --show-sdk-version | grep -E '^18\.5(\.[0-9]+)?$'
