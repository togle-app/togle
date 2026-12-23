#!/bin/sh
set -eu
umask 077
bundle=$(dirname "$(readlink -f "$0")")
TOGLE_DEV_REVISION=${bundle##*/build-}
unset TOGLE_DATA TOGLE_HEADLESS_RELAY
export TOGLE_DEV_REVISION
exec node "$bundle/cli.mjs" "$@"
