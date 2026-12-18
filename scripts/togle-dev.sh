#!/bin/sh
set -eu
umask 077
bundle=$(dirname "$(readlink -f "$0")")
TOGLE_DEV_REVISION=${bundle##*/build-}
defaults="${XDG_CONFIG_HOME:-$HOME/.config}/togle-dev/defaults"
CODEX_HOME="$defaults/codex"
CLAUDE_CONFIG_DIR="$defaults/claude"
HERMES_HOME="$defaults/hermes"
unset TOGLE_DATA TOGLE_HEADLESS_RELAY OPENAI_API_KEY CODEX_API_KEY ANTHROPIC_API_KEY ANTHROPIC_AUTH_TOKEN CLAUDE_CODE_OAUTH_TOKEN
export TOGLE_DEV_REVISION CODEX_HOME CLAUDE_CONFIG_DIR HERMES_HOME
mkdir -p "$CODEX_HOME" "$CLAUDE_CONFIG_DIR" "$HERMES_HOME"
exec node "$bundle/cli.mjs" "$@"
