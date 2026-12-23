#!/bin/sh
# Installs Togle for the current Linux user. The package comes from a GitHub release and is checked against Togle's
# release key before anything in it runs. scripts/release-key.mjs writes the key, the release and the package's own
# install script into this one:
#   native-linux-installer        saves install-native-linux.sh for the desktop app
#   native-linux-host-installer   saves install-native-linux-host.sh for a computer without a desktop
set -eu

RELEASE_SOURCE='https://api.github.com/repos/togle-app/togle/releases/__TOGLE_RELEASE_TARGET__'
RELEASES="${TOGLE_INSTALL_RELEASES:-$RELEASE_SOURCE}"
PUBLIC_KEY='__TOGLE_RELEASE_PUBLIC_KEY__'
mode='__TOGLE_RELEASE_INSTALL_MODE__'

die() {
  printf '%s\n' "$1" >&2
  exit 1
}

case "$PUBLIC_KEY" in
  __*) die 'This install script has no release key written in. Get it from a published Togle release.' ;;
esac
host_action=
case "$mode" in
  native-desktop)
    [ "$#" -eq 0 ] || die 'The Native Linux desktop installer takes no options.'
    product='Togle Native Desktop' ;;
  native-host)
    [ "$#" -le 1 ] || die 'Use --wait, --status, --rollback or --recover.'
    host_action=${1:-}
    case "$host_action" in ''|--wait|--status|--rollback|--recover) ;; *) die 'Use --wait, --status, --rollback or --recover.' ;; esac
    product='Togle Native Host' ;;
  *) die 'This install script has no package written in. Get it from a published Togle release.' ;;
esac
kind=${mode#native-}
release_target=${RELEASE_SOURCE##*/}
case "$release_target" in *-beta.*) host_instance=preview-beta ;; *) host_instance=preview-stable ;; esac

platform=${TOGLE_INSTALL_PLATFORM:-}
if [ -z "$platform" ]; then platform="$(uname -s)-$(uname -m)"; fi
case "$platform" in
  Linux-x86_64|linux-x64) architecture=x64 ;;
  Linux-aarch64|Linux-arm64|linux-aarch64|linux-arm64) architecture=arm64 ;;
  *) die "Togle Native has no $kind build for $platform." ;;
esac

need() { command -v "$1" >/dev/null 2>&1 || die "Togle's installer needs $1."; }
need curl
need openssl

request() {
  curl -q -sSL --connect-timeout 15 --speed-limit 1024 --speed-time 45 \
    -H 'User-Agent: togle-install' "$@"
}

fetch() {
  request --retry 3 --retry-all-errors --retry-max-time 60 "$@"
}

download_build() {
  build_url=$1
  build_file=$2
  for attempt in 1 2 3 4; do
    set --
    if [ -s "$build_file" ]; then set -- --continue-at -; fi
    if request --fail "$@" --output "$build_file" "$build_url"; then
      return 0
    else
      status=$?
    fi
    # If the server will not honor a range, start a fresh download on the next attempt.
    if [ "$#" -gt 0 ]; then
      case "$status" in 22|33|36) rm -f "$build_file" ;; esac
    fi
    if [ "$attempt" -lt 4 ]; then
      printf 'Retrying the download of %s...\n' "${build_file##*/}"
      sleep "$attempt"
    fi
  done
  return 1
}

work=$(mktemp -d)
stage=''
cleanup() {
  if [ -n "$stage" ]; then rm -rf "$stage"; fi
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

cat >"$work/native-worker.sh" <<'TOGLE_NATIVE_LINUX_WORKER'
__TOGLE_RELEASE_NATIVE_WORKER__
TOGLE_NATIVE_LINUX_WORKER

case "$host_action" in
  --status|--rollback|--recover)
    TOGLE_NATIVE_DEPLOY_INSTANCE="$host_instance" sh "$work/native-worker.sh" "$host_action"
    exit ;;
esac

status=$(fetch --write-out '%{http_code}' --output "$work/release.json" "$RELEASES") || die "Couldn't reach GitHub Releases. Try again in a moment."
no_stable='No stable Linux release of Togle is available yet.'
if [ "$release_target" = latest ]; then
  if [ "$status" = 404 ] || grep -Eq '"prerelease"[[:space:]]*:[[:space:]]*true' "$work/release.json"; then
    die "$no_stable"
  fi
fi
if [ "$status" != 200 ]; then die "Couldn't find the Togle release on GitHub (HTTP $status)."; fi
if grep -Eq '"draft"[[:space:]]*:[[:space:]]*true' "$work/release.json"; then die 'This release is a draft.'; fi

tag=$(grep -Eo '"tag_name"[[:space:]]*:[[:space:]]*"[^"]+"' "$work/release.json" | sed -E 's/^[^:]+:[[:space:]]*"([^"]+)"$/\1/' | head -n 1)
printf '%s\n' "$tag" | grep -Eq '^v[0-9]+[.][0-9]+[.][0-9]+(-beta[.][0-9]+)?$' || die "Couldn't read the Togle release version from GitHub."
case "$release_target" in
  latest)
    case "$tag" in *-beta.*) die "$no_stable" ;; esac ;;
  "$tag") ;;
  *) die "Expected Togle $release_target, but the release listing returned $tag." ;;
esac
assets=$(grep -Eo '"browser_download_url"[[:space:]]*:[[:space:]]*"https?://[^"]+"' "$work/release.json" \
  | sed -E 's/^[^:]+:[[:space:]]*"([^"]+)"$/\1/')
asset_url() { printf '%s\n' "$assets" | awk -F / -v name="$1" '$NF == name { print; exit }'; }
name="Togle-Native-${tag#v}-linux-$architecture-$kind.tar.gz"
url=$(asset_url "$name")
[ -n "$url" ] || die "$product $tag has no signed build for $platform."

manifest=$(asset_url 'togle-update.json')
signature=$(asset_url 'togle-update.json.sig')
[ -n "$manifest" ] && [ -n "$signature" ] || die "Togle $tag has no signed installer manifest."
fetch --fail --output "$work/togle-update.json" "$manifest" || die "Couldn't download the installer manifest. Try again in a moment."
fetch --fail --output "$work/togle-update.json.sig" "$signature" || die "Couldn't download the release signature. Try again in a moment."
printf '%s\n' "$PUBLIC_KEY" > "$work/release.pub"
# RSA-3072, SHA-256, PKCS #1 v1.5: the signature release-key.mjs makes.
if ! openssl dgst -sha256 -verify "$work/release.pub" -signature "$work/togle-update.json.sig" "$work/togle-update.json" >/dev/null 2>&1; then
  die "The download does not match Togle's release key, so nothing was installed."
fi
# Read the signed fields from the JSON layout emitted by release-key.mjs.
signed_tag=$(awk -F '"' '/^  "tag": / { print $4; exit }' "$work/togle-update.json")
[ "$signed_tag" = "$tag" ] || die 'The signed release version does not match the selected release.'
entry=$(awk -F '"' -v name="$name" '
  $0 == "  \"schema\": 1," { schema = 1 }
  $0 == "  \"assets\": {" { assets = 1; next }
  $0 == "  }" { assets = 0; next }
  assets && $0 == "    \"" name "\": {" { asset = 1; next }
  asset && /^    \}/ { asset = 0; next }
  asset && /^      "sha256": "[a-f0-9]+",$/ { hash = $4 }
  asset && /^      "size": [1-9][0-9]*$/ { size = substr($3, 3) }
  END {
    if (!schema || length(hash) != 64 || size == "") exit 1
    print hash, size
  }
' "$work/togle-update.json") || die 'The signed release details do not describe this installer.'

if [ "$kind" = host ]; then
  [ "${entry#* }" -le 402653184 ] || die 'The signed Native Host bundle is too large.'
fi

echo "Downloading $name..."
download_build "$url" "$work/$name" || die "Couldn't download $name. Try again in a moment."
size=$(wc -c < "$work/$name" | tr -d '[:space:]')
checksum=$(openssl dgst -sha256 -r "$work/$name") || die 'Could not read the installer checksum.'
if [ "$size" != "${entry#* }" ] || [ "${checksum%% *}" != "${entry%% *}" ]; then
  die 'The installer does not match the signed release.'
fi
archive_signature=$(asset_url "$name.sig")
[ -n "$archive_signature" ] || die "The Native $kind bundle has no release signature."
fetch --fail --output "$work/$name.sig" "$archive_signature" || die "Could not download the Native $kind bundle signature."
openssl dgst -sha256 -verify "$work/release.pub" -signature "$work/$name.sig" "$work/$name" >/dev/null 2>&1 ||
  die "The Native $kind bundle signature did not verify."
echo "Signature checked."
if [ "${TOGLE_INSTALL_DRY_RUN:-0}" = 1 ]; then echo "Checked, not installed: $name"; exit 0; fi

if [ "$kind" = host ]; then
  TOGLE_NATIVE_DEPLOY_INSTANCE="$host_instance" sh "$work/native-worker.sh" ${host_action:+"$host_action"} --signed-key \
    "$tag" "$work/togle-update.json" "$work/togle-update.json.sig" "$work/$name" "$work/release.pub" "$work/$name.sig"
  exit 0
fi

launcher=$(sh "$work/native-worker.sh" --signed-key "$tag" "$work/togle-update.json" \
  "$work/togle-update.json.sig" "$work/$name" "$work/release.pub" "$work/$name.sig")
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
case "$data_home" in /*) ;; *) data_home="$HOME/.local/share" ;; esac
applications="$data_home/applications"
mkdir -p "$applications"
stage=$(mktemp -d "$applications/.togle-native-dev.XXXXXX")
icon="${launcher%/*}/togle.svg"
cat >"$stage/togle.svg" <<'TOGLE_NATIVE_LINUX_ICON'
__TOGLE_RELEASE_NATIVE_ICON__
TOGLE_NATIVE_LINUX_ICON
mv -f "$stage/togle.svg" "$icon"
# Desktop Entry quoting escapes special characters twice inside a quoted Exec argument.
executable=$(printf '%s' "$launcher" | sed 's/\\/\\\\\\\\/g; s/["$`]/\\\\&/g; s/%/%%/g')
printf '[Desktop Entry]\nType=Application\nName=%s\nExec="%s"\nTerminal=false\nCategories=Office;\nIcon=%s\n' \
  'Togle Native Dev' "$executable" "$(printf '%s' "$icon" | sed 's/\\/\\\\/g')" > "$stage/app.togle.native.dev.desktop"
mv -f "$stage/app.togle.native.dev.desktop" "$applications/app.togle.native.dev.desktop"
printf 'Togle Native Desktop is installed. Open it with "%s" or from your applications menu.\n' "$launcher"
