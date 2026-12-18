#!/bin/bash
set -e

source "$REACT_NATIVE_PATH/scripts/xcode/with-environment.sh"
export PROJECT_ROOT="$PROJECT_DIR/.."
cd "$PROJECT_ROOT"

if [[ "$PRODUCT_BUNDLE_IDENTIFIER" = app.togle.mobile.dev ]]; then
  # Metro and an embedded simulator build both use Dev. Change only the copied app resources.
  export TOGLE_RELEASE_CHANNEL=dev
  export TOGLE_DEV_BUNDLE=1
  cp "$PROJECT_ROOT/dev-generated/Expo.plist" "$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH/Expo.plist"
else
  [[ "$CONFIGURATION" != Debug ]] || exit 1
  unset TOGLE_DEV_BUNDLE TOGLE_RELEASE_CHANNEL
  if [[ "${TOGLE_MOBILE_UPDATE_CHANNEL:-beta}" = production ]]; then
    [[ "$PRODUCT_BUNDLE_IDENTIFIER" = app.togle.mobile.production ]] || exit 1
  else
    [[ "$PRODUCT_BUNDLE_IDENTIFIER" = app.togle.mobile ]] || exit 1
  fi
fi

if [[ -z "$ENTRY_FILE" ]]; then
  export ENTRY_FILE="$("$NODE_BINARY" -e "require('expo/scripts/resolveAppEntry')" "$PROJECT_ROOT" ios absolute)"
fi
if [[ -z "$CLI_PATH" ]]; then
  export CLI_PATH="$("$NODE_BINARY" --print "require.resolve('@expo/cli', { paths: [require.resolve('expo/package.json')] })")"
fi
export BUNDLE_COMMAND=export:embed
exec /bin/bash "$REACT_NATIVE_PATH/scripts/react-native-xcode.sh"
