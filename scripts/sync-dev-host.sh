#!/bin/sh
# Executed via SSH with one compressed Dev bundle on stdin. Nothing here invokes a release installer.
set -eu
umask 077
fail() { echo "Togle Dev: $*" >&2; exit 1; }
[ "$(id -u)" -ne 0 ] || fail "use a regular Linux user"
[ "$(uname -s)" = Linux ] || fail "use a Linux host"
for tool in node npm tar flock sha256sum bwrap; do command -v "$tool" >/dev/null || fail "install $tool first"; done
node -e "const [major,minor] = process.versions.node.split('.').map(Number); if (major < 22 || (major === 22 && minor < 12)) process.exit(1)" || fail "install Node 22.12 or later"
root="${XDG_DATA_HOME:-$HOME/.local/share}/togle-dev"
bin="$HOME/.local/bin"
command="$bin/togle-dev"
case "$root" in /*) ;; *) fail "use an absolute XDG_DATA_HOME";; esac
mkdir -p "$bin" "$(dirname "$root")"
if mkdir "$root" 2>/dev/null; then printf 'togle-dev-v1\n' > "$root/.owner"; fi
[ ! -L "$root" ] && [ -d "$root" ] && [ "$(stat -c %u:%a "$root")" = "$(id -u):700" ] &&
  [ "$(cat "$root/.owner")" = togle-dev-v1 ] || fail "choose a private Dev installation directory"
exec 9>"$root/sync.lock"
flock -n 9 || fail "another Dev sync is running"
old=
if [ -e "$command" ] || [ -L "$command" ]; then
  old=$(readlink "$command") || fail "an unrelated togle-dev command already exists"
  [ "$(dirname "$(dirname "$old")")" = "$root" ] &&
    echo "$old" | grep -Eq '/build-[0-9a-f]{16}/togle-dev$' && [ -x "$old" ] || fail "unexpected Dev launcher"
fi
if [ -n "${probe:-}" ]; then
  echo "$probe" | grep -Eq '^[0-9a-f]{16}$' || fail "invalid Dev revision"
  if [ "$old" = "$root/build-$probe/togle-dev" ] && "$old" status 2>/dev/null | grep -Fxq "Dev build: $probe"; then
    echo "Togle Dev $probe is already running. No upload needed."
    exit 0
  fi
  exit 76
fi
stage=$(mktemp -d "$root/.incoming.XXXXXXXX")
cleanup() {
  case "$stage" in "$root"/.incoming.????????) rm -rf -- "$stage" ;; esac
}
trap cleanup EXIT
tar -xzf - --no-same-owner -C "$stage"
revision=$(cat "$stage/revision")
echo "$revision" | grep -Eq '^[0-9a-f]{16}$' || fail "invalid Dev revision"
target="$root/build-$revision"
if [ "$old" = "$target/togle-dev" ] && "$old" status 2>/dev/null | grep -Fxq "Dev build: $revision"; then
  echo "Togle Dev $revision is already running."
  exit 0
fi
# Linux builds its native terminal module once per locked dependency set and Node ABI.
native="$root/native-$(node -p process.versions.modules)-$(sha256sum "$stage/package-lock.json" | cut -c1-16)"
if [ ! -f "$native/.ready" ]; then
  mkdir -p "$native"
  cp "$stage/package.json" "$stage/package-lock.json" "$native/"
  (
    cd "$native"
    if [ -f /usr/include/node/node.h ]; then export npm_config_nodedir=/usr; fi
    npm ci --no-audit --no-fund --omit=dev
    node -e "require('node-pty')"
    touch .ready
  )
fi
if [ ! -d "$target" ]; then
  ln -s "$native/node_modules" "$stage/node_modules"
  chmod 700 "$stage/togle-dev"
  mv -T "$stage" "$target"
  stage=
fi
new="$target/togle-dev"
"$new" --help >/dev/null
"$new" check-isolation
if [ -n "$old" ]; then
  result=0
  "$old" dev-handoff || result=$?
  if [ "$result" = 75 ]; then echo 'Togle Dev is busy. Finish the active task or terminal and sync again.' >&2; exit 75; fi
  [ "$result" = 0 ] || fail "could not safely restart Dev"
fi
if ! status=$("$new" start) || ! printf '%s\n' "$status" | grep -Fxq "Dev build: $revision"; then
  if [ -n "$old" ]; then "$old" start >/dev/null || true; fi
  fail "Dev failed to start. Check the Dev host log."
fi
ln -sfnT "$new" "$command"
printf '%s\n' "$status"
# Keep the prior bundle for recovery. Remove only earlier complete bundles owned by this sync.
for prior in "$root"/build-*; do
  [ "$prior" != "$target" ] && [ "$prior/togle-dev" != "$old" ] && [ ! -L "$prior" ] && [ -f "$prior/revision" ] || continue
  previous=$(cat "$prior/revision")
  echo "$previous" | grep -Eq '^[0-9a-f]{16}$' && [ "$prior" = "$root/build-$previous" ] || continue
  rm -rf -- "$prior"
done
