#!/bin/bash
set -e

source "$REACT_NATIVE_PATH/scripts/xcode/with-environment.sh"
export PROJECT_ROOT="$PROJECT_DIR/.."
cd "$PROJECT_ROOT"

if [[ -z "$ENTRY_FILE" ]]; then
  export ENTRY_FILE="$("$NODE_BINARY" -e "require('expo/scripts/resolveAppEntry')" "$PROJECT_ROOT" ios absolute)"
fi
if [[ -z "$CLI_PATH" ]]; then
  export CLI_PATH="$("$NODE_BINARY" --print "require.resolve('@expo/cli', { paths: [require.resolve('expo/package.json')] })")"
fi
export BUNDLE_COMMAND=export:embed
exec /bin/bash "$REACT_NATIVE_PATH/scripts/react-native-xcode.sh"
