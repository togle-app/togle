#!/bin/sh
# Installs Togle Free for the current user after checking the download against Togle's release key.
# Beta:   curl -fsSL https://togle.app/beta/install.sh | sh
# Stable: curl -fsSL https://togle.app/stable/install.sh | sh
set -eu

RELEASE_SOURCE='https://api.github.com/repos/togle-app/togle/releases/__TOGLE_RELEASE_TARGET__'
RELEASES="${TOGLE_INSTALL_RELEASES:-$RELEASE_SOURCE}"
PUBLIC_KEY='__TOGLE_RELEASE_PUBLIC_KEY__'
app_name=Togle
app_directory=togle
app_profile=Togle
install_name='Togle Free'
if [ '__TOGLE_RELEASE_INSTALL_CHANNEL__' = beta ]; then
  app_name='Togle Beta'
  app_directory=togle-beta
  app_profile=togle-beta
  install_name='Togle Beta'
fi

die() {
  printf '%s\n' "$1" >&2
  exit 1
}

mode='__TOGLE_RELEASE_INSTALL_MODE__'
managed_update=0
native_host_action=
case "$mode" in
  native-desktop)
    [ "$#" -eq 0 ] || die 'The Native Linux desktop installer takes no options.' ;;
  native-host)
    [ "$#" -le 1 ] || die 'Use --wait, --status, --rollback or --recover.'
    native_host_action=${1:-}
    case "$native_host_action" in ''|--wait|--status|--rollback|--recover) ;; *) die 'Use --wait, --status, --rollback or --recover.' ;; esac ;;
  *)
    for arg in "$@"; do
      case "$arg" in
        --headless|--connector) mode=host ;;
        --managed-update) mode=host; managed_update=1 ;;
        --desktop) mode=desktop ;;
        *) printf 'Unknown option: %s\n' "$arg" >&2; exit 2 ;;
      esac
    done ;;
esac
case "$PUBLIC_KEY" in
  __*) die "This install script has no release key written in. Get it from https://togle.app/beta/install.sh." ;;
esac
release_target=${RELEASE_SOURCE##*/}
if [ "$mode" = native-host ]; then
  case "$release_target" in *-beta.*) native_host_instance=preview-beta ;; *) native_host_instance=preview-stable ;; esac
fi
if [ "$managed_update" = 1 ]; then
  # A bundled installer is pinned to its own release for manual use. The running host selects the managed target.
  release_target=${RELEASES##*/}
  target_pattern='^v[0-9]+[.][0-9]+[.][0-9]+$'
  if [ "$app_directory" = togle-beta ]; then target_pattern='^v[0-9]+[.][0-9]+[.][0-9]+-beta[.][0-9]+$'; fi
  printf '%s\n' "$release_target" | grep -Eq "$target_pattern" || die "Choose a specific $app_name release to update."
fi

platform=${TOGLE_INSTALL_PLATFORM:-}
if [ -z "$platform" ]; then
  os=$(uname -s)
  arch=$(uname -m)
  if [ "$os" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then
    arch=arm64
  fi
  platform="$os-$arch"
fi
if [ "$mode" = auto ]; then
  case "$platform" in
    Linux-*|linux-*)
      if [ "$app_directory" = togle-beta ] && [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then mode=host; fi
      ;;
  esac
fi
prefix=Togle
if [ "$mode" = native-desktop ] || [ "$mode" = native-host ]; then
  prefix=Togle-Native
  native_kind=${mode#native-}
  case "$platform" in
    Linux-x86_64|linux-x64) suffixes="-linux-x64-$native_kind.tar.gz" ;;
    Linux-aarch64|Linux-arm64|linux-aarch64|linux-arm64) suffixes="-linux-arm64-$native_kind.tar.gz" ;;
    *) die "Togle Native has no $native_kind build for $platform." ;;
  esac
elif [ "$mode" = host ]; then
  case "$platform" in
    Linux-x86_64|linux-x64) suffixes='-linux-x64-host.tar.gz' ;;
    Linux-aarch64|Linux-arm64|linux-aarch64|linux-arm64) suffixes='-linux-arm64-host.tar.gz' ;;
    *) die "$app_name has no terminal build for $platform." ;;
  esac
else
case "$platform" in
  Darwin-arm64|darwin-arm64) suffixes='-arm64-mac.zip' ;;
  Darwin-x86_64|darwin-x64) suffixes='-x64-mac.zip -mac.zip' ;;
  Linux-x86_64|linux-x64) suffixes='-x64.AppImage .AppImage' ;;
  *) die "Togle Free has no build for $platform yet." ;;
esac
fi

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
lock=''
backup=''
cleanup() {
  if [ -n "$backup" ] && [ -e "$backup" ] && [ ! -e "$app" ]; then
    mv "$backup" "$app" || {
      printf 'Your previous Togle app is at %s.\n' "$backup" >&2
      stage=''
    }
  fi
  if [ -n "$stage" ]; then rm -rf "$stage"; fi
  if [ -n "$lock" ]; then rmdir "$lock"; fi
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

if [ "$mode" = native-desktop ] || [ "$mode" = native-host ]; then
  cat >"$work/native-worker.sh" <<'TOGLE_NATIVE_LINUX_WORKER'
__TOGLE_RELEASE_NATIVE_WORKER__
TOGLE_NATIVE_LINUX_WORKER
fi

if [ "$mode" = native-host ]; then
  case "$native_host_action" in
    --status|--rollback|--recover)
      TOGLE_NATIVE_DEPLOY_INSTANCE="$native_host_instance" sh "$work/native-worker.sh" "$native_host_action"
      exit ;;
  esac
fi

status=$(fetch --write-out '%{http_code}' --output "$work/release.json" "$RELEASES") || die "Couldn't reach GitHub Releases. Try again in a moment."
no_stable='No stable release of Togle Free is available yet. The beta command is at https://togle.app/beta/install.sh.'
if [ "$release_target" = latest ]; then
  if [ "$status" = 404 ] || grep -Eq '"prerelease"[[:space:]]*:[[:space:]]*true' "$work/release.json"; then
    die "$no_stable"
  fi
fi
if [ "$status" != 200 ]; then die "Couldn't find the Togle Free release on GitHub (HTTP $status)."; fi
if grep -Eq '"draft"[[:space:]]*:[[:space:]]*true' "$work/release.json"; then die 'This release is a draft.'; fi

tag=$(grep -Eo '"tag_name"[[:space:]]*:[[:space:]]*"[^"]+"' "$work/release.json" | sed -E 's/^[^:]+:[[:space:]]*"([^"]+)"$/\1/' | head -n 1)
printf '%s\n' "$tag" | grep -Eq '^v[0-9]+[.][0-9]+[.][0-9]+(-beta[.][0-9]+)?$' || die "Couldn't read the Togle Free release version from GitHub."
case "$release_target" in
  latest)
    case "$tag" in *-beta.*) die "$no_stable" ;; esac ;;
  "$tag") ;;
  *) die "Expected Togle $release_target, but the release listing returned $tag." ;;
esac
version=${tag#v}
assets=$(grep -Eo '"browser_download_url"[[:space:]]*:[[:space:]]*"https?://[^"]+"' "$work/release.json" \
  | sed -E 's/^[^:]+:[[:space:]]*"([^"]+)"$/\1/')
asset_url() { printf '%s\n' "$assets" | awk -F / -v name="$1" '$NF == name { print; exit }'; }
url=''
for suffix in $suffixes; do
  name="$prefix-$version$suffix"
  url=$(asset_url "$name")
  if [ -n "$url" ]; then break; fi
done
if [ -z "$url" ]; then
  if [ "$mode" = host ]; then die "$app_name $tag has no signed terminal build for $platform."; fi
  if [ "$mode" = native-desktop ]; then die "Togle Native Desktop $tag has no signed build for $platform."; fi
  if [ "$mode" = native-host ]; then die "Togle Native Host $tag has no signed build for $platform."; fi
  die "Togle Free $tag has no build for $platform with a release signature."
fi
name=${url##*/}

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

if [ "$mode" = native-host ]; then
  [ "${entry#* }" -le 402653184 ] || die 'The signed Native Host bundle is too large.'
fi

echo "Downloading $name..."
download_build "$url" "$work/$name" || die "Couldn't download $name. Try again in a moment."
size=$(wc -c < "$work/$name" | tr -d '[:space:]')
checksum=$(openssl dgst -sha256 -r "$work/$name") || die 'Could not read the installer checksum.'
if [ "$size" != "${entry#* }" ] || [ "${checksum%% *}" != "${entry%% *}" ]; then
  die 'The installer does not match the signed release.'
fi
if [ "$mode" = native-desktop ] || [ "$mode" = native-host ]; then
  archive_signature=$(asset_url "$name.sig")
  [ -n "$archive_signature" ] || die "The Native $native_kind bundle has no release signature."
  fetch --fail --output "$work/$name.sig" "$archive_signature" || die "Could not download the Native $native_kind bundle signature."
  openssl dgst -sha256 -verify "$work/release.pub" -signature "$work/$name.sig" "$work/$name" >/dev/null 2>&1 ||
    die "The Native $native_kind bundle signature did not verify."
fi
echo "Signature checked."
if [ "${TOGLE_INSTALL_DRY_RUN:-0}" = 1 ]; then echo "Checked, not installed: $name"; exit 0; fi

desktop_entry() (
  # Desktop Entry quoting escapes special characters twice inside a quoted Exec argument.
  executable=$(printf '%s' "$1" | sed 's/\\/\\\\\\\\/g; s/["$`]/\\\\&/g; s/%/%%/g')
  printf '[Desktop Entry]\nType=Application\nName=%s\nExec="%s"\nTerminal=false\nCategories=Office;\n' "$2" "$executable"
  if [ "$#" -gt 2 ]; then printf 'Icon=%s\n' "$(printf '%s' "$3" | sed 's/\\/\\\\/g')"; fi
)

if [ "$mode" = native-desktop ]; then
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
  desktop_entry "$launcher" 'Togle Native Dev' "$icon" > "$stage/app.togle.native.dev.desktop"
  mv -f "$stage/app.togle.native.dev.desktop" "$applications/app.togle.native.dev.desktop"
  printf 'Togle Native Desktop is installed. Open it with "%s" or from your applications menu.\n' "$launcher"
  exit 0
fi

if [ "$mode" = native-host ]; then
  set --
  if [ "$native_host_action" = --wait ]; then set -- --wait; fi
  TOGLE_NATIVE_DEPLOY_INSTANCE="$native_host_instance" sh "$work/native-worker.sh" "$@" --signed-key \
    "$tag" "$work/togle-update.json" "$work/togle-update.json.sig" "$work/$name" "$work/release.pub" "$work/$name.sig"
  exit 0
fi

find_host_process() {
  profile="${TOGLE_DATA:-${XDG_CONFIG_HOME:-$HOME/.config}/$app_profile/host}"
  install_dir=$(cd "$dir" && pwd -P) || return 1
  for process in /proc/[0-9]*; do
    [ "$process/cwd" -ef "$profile" ] || continue
    runtime=$(readlink "$process/exe" 2>/dev/null) || continue
    case "$runtime" in "$install_dir"/host-*/togle/node) ;; *) continue ;; esac
    if { tr '\000' '\n' < "$process/cmdline"; } 2>/dev/null | grep -Fqx -e "${runtime%/node}/host.mjs"; then
      return 0
    fi
  done
  return 1
}

host_tasks_idle() {
  "$stage/togle/node" - "$host" "$remote_control" <<'CHECK_TASKS'
const { execFileSync } = require('node:child_process')
const [, , launcher, remoteControl] = process.argv
const read = (...args) => execFileSync(launcher, args, {
  encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'], timeout: 6000
})
const idle = state => ['idle', 'stopped', 'failed'].includes(state)
try {
  const list = read('tasks').trimEnd()
  if (list === 'No tasks.') process.exit(0)
  const rows = list.split('\n')
  // The legacy API returns at most 60 rows. A full list might hide active tasks.
  if (rows.length >= 60) process.exit(1)
  for (const row of rows) {
    const [key] = row.split('\t')
    if (!key) process.exit(1)
    const { task } = JSON.parse(read('show', key))
    if (task.key !== key || typeof task.mine !== 'boolean') process.exit(1)
    // Sessions started independently of Togle keep running when its service restarts.
    if (!task.mine) continue
    if (!idle(task.state) || task.commandsRunning !== false || task.pending?.length !== 0) {
      process.exit(1)
    }
    // The running host can only receive remote actions on sessions it manages.
    if (remoteControl === 'on') process.exit(2)
  }
} catch {
  process.exit(1)
}
CHECK_TASKS
}

if [ "$mode" = host ]; then
  need tar
  data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
  case "$data_home" in /*) ;; *) data_home="$HOME/.local/share" ;; esac
  dir="$data_home/$app_directory"
  bin="$HOME/.local/bin"
  launcher="$bin/$app_directory"
  mkdir -p "$dir" "$bin"
  if ! mkdir "$dir/.host-install-lock" 2>/dev/null; then
    die "Another $app_name host installation is in progress."
  fi
  lock="$dir/.host-install-lock"
  if [ -e "$launcher" ] || [ -L "$launcher" ]; then
    case "$(readlink "$launcher" || true)" in
      "$dir"/host-*/togle/"$app_directory") ;;
      *) die "The file $launcher already exists. Move it aside before installing $app_name." ;;
    esac
  fi
  stage=$(mktemp -d "$dir/host-$version.XXXXXX")
  tar -xzf "$work/$name" -C "$stage" --no-same-owner
  host="$stage/togle/$app_directory"
  [ -x "$host" ] && [ -x "$stage/togle/node" ] || die "The signed $app_name host is missing its launcher or runtime."
  if [ -f "$stage/togle/isolation.mjs" ]; then
    "$host" check-isolation || die 'The Linux agent sandbox is unavailable. Togle did not stop the existing host.'
  fi
  setup_command=''
  previous_host=''
  if host_status=$("$host" status 2>/dev/null) && [ -n "$host_status" ]; then
    find_host_process || die 'Could not identify the running Togle service. The installer left it running.'
    case "$runtime" in
      "$install_dir"/host-"$version".*/togle/node)
        host="${runtime%/node}/$app_directory"
        ;;
      *)
        previous_host="${runtime%/node}/$app_directory"
        if [ "$managed_update" = 1 ]; then
          # The live host checks this update's ticket, permissions and all local work together before it stops.
          while :; do
            if "$previous_host" update-handoff "$version" "${TOGLE_HOST_UPDATE_TICKET:-}"; then
              break
            else
              result=$?
            fi
            [ "$result" = 75 ] && [ "${TOGLE_HOST_UPDATE_MODE:-}" = when-idle ] || die 'The host could not restart for the update.'
            sleep 10
          done
        else
          remote_control=off
          if printf '%s\n' "$host_status" | grep -Fxq 'Remote control: on'; then remote_control=on; fi
          if host_tasks_idle; then
            printf '%s\n' 'Restarting the Togle service to finish the upgrade...'
            "$host" shutdown >/dev/null || die 'Could not shut down the previous Togle service. Try the install command again.'
          else
            if [ "$?" = 2 ]; then
              die 'Pause remote control on the host, then run the install command again to upgrade.'
            fi
            die 'Could not confirm that all Togle tasks are idle. Run the install command again when the host is idle.'
          fi
        fi
        for attempt in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
          if [ "$(readlink "$process/exe" 2>/dev/null || true)" != "$runtime" ]; then break; fi
          sleep 0.5
        done
        [ "$(readlink "$process/exe" 2>/dev/null || true)" != "$runtime" ] || die 'Togle is still shutting down. Run the install command again in a moment.'
        setup_command=setup
        ;;
    esac
  elif [ "$managed_update" = 1 ]; then
    die 'The Togle host being updated is no longer running.'
  fi
  if ! "$host" start; then
    if [ -n "$previous_host" ]; then "$previous_host" start >/dev/null 2>&1 || true; fi
    die "$app_name was downloaded, but its background host could not start."
  fi
  if [ "$host" = "$stage/togle/$app_directory" ]; then stage=''; fi
  ln -sfnT "$host" "$launcher"
  rmdir "$lock"
  lock=''
  printf '%s is installed and running. Check it with "%s" status.\n' "$app_name" "$launcher"
  # The install script may have arrived through a pipe. Setup reads the terminal itself.
  if [ -t 1 ] && ( : </dev/tty ) 2>/dev/null; then
    if "$launcher" ${setup_command:+"$setup_command"} </dev/tty; then exit 0; fi
  fi
  printf 'Run "%s" setup in your terminal to continue.\n' "$launcher"
  exit 0
fi

case "$platform" in
  Darwin*|darwin*)
    need ditto
    need syspolicy_check
    applications="$HOME/Applications"
    app="$applications/$app_name.app"
    mkdir -p "$applications"
    if ! mkdir "$applications/.$app_directory-install-lock" 2>/dev/null; then
      die "Another $install_name installation is in progress in ~/Applications."
    fi
    lock="$applications/.$app_directory-install-lock"
    stage=$(mktemp -d "$applications/.$app_directory-install.XXXXXX")
    ditto -x -k "$work/$name" "$stage"
    if [ ! -d "$stage/$app_name.app" ] || ! syspolicy_check distribution "$stage/$app_name.app"; then
      die "macOS could not verify the $install_name app. Your previous installation is still available if you had one."
    fi
    if pgrep -u "$(id -u)" -x "$app_name" >/dev/null 2>&1; then
      die "Quit $app_name and run the install command again."
    fi
    if [ -e "$app" ] || [ -L "$app" ]; then
      backup="$stage/previous.app"
      mv "$app" "$backup"
    fi
    mv "$stage/$app_name.app" "$app"
    echo "$install_name is installed in ~/Applications. Open $app_name from Finder."
    ;;
  *)
    data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
    case "$data_home" in /*) ;; *) data_home="$HOME/.local/share" ;; esac
    dir="$data_home/$app_directory"
    mkdir -p "$dir" "$data_home/applications"
    stage=$(mktemp -d "$data_home/.$app_directory-install.XXXXXX")
    cp "$work/$name" "$stage/Togle.AppImage"
    cat > "$stage/$app_directory" <<'LAUNCHER'
#!/bin/sh
if [ ! -r /dev/fuse ] || [ ! -w /dev/fuse ] || ! ldconfig -p 2>/dev/null | grep -Fq 'libfuse.so.2'; then
  export APPIMAGE_EXTRACT_AND_RUN=1
fi
exec "$(dirname "$0")/Togle.AppImage" "$@"
LAUNCHER
    chmod 755 "$stage/Togle.AppImage" "$stage/$app_directory"
    desktop_entry "$dir/$app_directory" "$app_name" > "$stage/$app_directory.desktop"
    mv -f "$stage/Togle.AppImage" "$stage/$app_directory" "$dir/"
    mv -f "$stage/$app_directory.desktop" "$data_home/applications/$app_directory.desktop"
    echo "$install_name is installed. Open $app_name from your applications menu."
    ;;
esac
