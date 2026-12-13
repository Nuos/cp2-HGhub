#!/usr/bin/env bash
set -euo pipefail
# Only for the iOS 13 branch. The standard Xcode 27 runner refuses this deployment target.
developer=/Applications/Xcode_16.4.app/Contents/Developer
test -x "$developer/usr/bin/xcodebuild"
echo "DEVELOPER_DIR=$developer" >> "${GITHUB_ENV:?Requires a GitHub Actions runner}"
export DEVELOPER_DIR="$developer"
xcodebuild -version | grep -E '^Xcode 16\.4$'
xcrun --sdk iphoneos --show-sdk-version | grep -E '^18\.5(\.[0-9]+)?$'

# Use the upstream universal XcodeGen executable, including its setting presets.
# The Intel runner may otherwise try a lengthy source build during ios init.
tools_dir="$(mktemp -d "${RUNNER_TEMP:?}/xcodegen.XXXXXX")"
archive="$tools_dir/xcodegen.zip"
curl --fail --location --max-time 90 --retry 2 --output "$archive" \
  https://github.com/yonaskolb/XcodeGen/releases/download/2.49.1/xcodegen.artifactbundle.zip
echo "ff0f326038509375ba0406181d6c3c395250c0a451e0a4cf4e7f918a6ee27529  $archive" | shasum -a 256 -c -
unzip -q "$archive" -d "$tools_dir"
bin="$tools_dir/xcodegen.artifactbundle/xcodegen-2.49.1-macosx/bin"
"$bin/xcodegen" --version
echo "$bin" >> "${GITHUB_PATH:?}"
