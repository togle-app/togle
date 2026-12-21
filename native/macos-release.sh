# Shared archive operations for the signed Native macOS release.
mac_release_fail() { printf '%s\n' "$*" >&2; exit 1; }

mac_release_tag() {
    printf '%s\n' "$1" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$' &&
        case "$1" in *[!a-z0-9.-]*) return 1 ;; esac
}

mac_release_revision() {
    [ "${#1}" -eq 64 ] || return 1
    case "$1" in *[!0-9a-f]*) return 1 ;; esac
}

mac_release_copy() (
    source=$1 destination=$2 maximum=$3
    [ -f "$source" ] || mac_release_fail "A signed Native Mac update file is missing."
    head -c "$((maximum + 1))" <"$source" >"$destination"
    size=$(LC_ALL=C wc -c <"$destination")
    [ "$size" -gt 0 ] && [ "$size" -le "$maximum" ] ||
        mac_release_fail "A signed Native Mac update file has an invalid size."
)

mac_release_index() (
    archive=$1 output=$2
    size=$(LC_ALL=C wc -c <"$archive")
    [ "$size" -gt 0 ] && [ "$size" -le 805306368 ] ||
        mac_release_fail "The Native Mac archive has an invalid size."
    LC_ALL=C unzip -Z -l "$archive" >"$output.index" ||
        mac_release_fail "Could not read the Native Mac archive."
    LC_ALL=C awk '
        BEGIN {
            a = "Togle Native Dev.app/"
            c = a "Contents/"
            dirs[a] = dirs[c] = dirs[c "MacOS/"] = dirs[c "Helpers/"] = 1
            dirs[c "Frameworks/"] = dirs[c "Resources/"] = dirs[c "_CodeSignature/"] = 1
            max[c "MacOS/togle-native-terminal"] = max[c "Helpers/togle-native-host"] = 536870912
            max[c "Frameworks/libghostty-vt.dylib"] = 134217728
            max[c "Resources/native-revision"] = 65
            max[c "Info.plist"] = 65536
            max[c "_CodeSignature/CodeResources"] = max[c "CodeResources"] = 1048576
        }
        NR == 1 && /^Archive:/ { next }
        NR == 2 && /^Zip file size:/ && $NF ~ /^[0-9]+$/ { entries = $NF; next }
        /^[0-9]+ files?,/ { trailer++; next }
        NF >= 10 && $4 ~ /^[0-9]+$/ {
            path = $0
            for (i = 0; i < 9; i++) sub(/^[^[:space:]]+[[:space:]]+/, "", path)
            if (++seen[path] > 1) bad = 1
            listed++
            if ((path in dirs) && $1 ~ /^d/ && $4 == 0) next
            if (!(path in max) || $1 !~ /^-/ || $4 < 1 || $4 > max[path]) { bad = 1; next }
            total += $4
            print $4 "\t" path
            next
        }
        { bad = 1 }
        END {
            for (path in max) if (!(path in seen)) bad = 1
            exit (bad || !entries || listed != entries || trailer != 1 || total > 1073741824)
        }
    ' "$output.index" >"$output" ||
        mac_release_fail "The signed archive does not contain the expected Native Mac app files."
)

mac_release_stage() (
    trusted_host=$1 tag=$2 arch=$3 manifest=$4 signature=$5 asset=$6 stage=$7
    mac_release_tag "$tag" || mac_release_fail "Invalid release tag."
    case "$arch" in arm64|x64) ;; *) mac_release_fail "Unsupported Native Mac release architecture." ;; esac
    name="Togle-Native-${tag#v}-$arch-mac.zip"
    [ "${asset##*/}" = "$name" ] || mac_release_fail "Choose the Native Mac bundle for $tag and $arch."
    snapshot="$stage/$name"
    mac_release_copy "$asset" "$snapshot" 805306368
    mac_release_copy "$manifest" "$stage/togle-update.json" 131072
    mac_release_copy "$signature" "$stage/togle-update.json.sig" 1024
    "$trusted_host" signed-macos verify-update "$stage/togle-update.json" "$stage/togle-update.json.sig" \
        "$tag" "$snapshot" >/dev/null || mac_release_fail "Signature verification failed. The Native Mac bundle was not staged."

    # The release has two Mach-O executables, one dylib, the signature resources and
    # the stapled ticket. Extract only these regular files to fixed paths.
    mac_release_index "$snapshot" "$stage/files" || exit 1
    published="$stage/published"
    mkdir "$published"
    tab=$(printf '\t')
    while IFS="$tab" read -r size entry; do
        destination="$published/$entry"
        mkdir -p -- "${destination%/*}"
        (
            ulimit -f "$(((size + 511) / 512 + 1))"
            unzip -p "$snapshot" "$entry" >"$destination"
        ) || mac_release_fail "Could not extract a Native Mac app file."
        [ "$(LC_ALL=C wc -c <"$destination")" -eq "$size" ] ||
            mac_release_fail "A Native Mac app file differs from its archived size."
        case "$entry" in */MacOS/togle-native-terminal|*/Helpers/togle-native-host) chmod 700 "$destination" ;; esac
    done <"$stage/files"
    contents="$published/Togle Native Dev.app/Contents"
    revision=$(cat "$contents/Resources/native-revision")
    mac_release_revision "$revision" || mac_release_fail "Invalid Native Mac app revision."
    checksum=$(shasum -a 256 "$snapshot")
    checksum=${checksum%% *}
    mac_release_revision "$checksum" || mac_release_fail "Could not identify the verified Mac archive."
    printf '%s\n' "$checksum" >"$published/archive.sha256"
    printf '%s\n' "$revision"
)

# The caller holds the per-cache publication lock on macOS.
mac_release_publish() (
    stage=$1 cache=$2 revision=$3
    mac_release_revision "$revision" || mac_release_fail "Invalid Native Mac app revision."
    destination="$cache/$revision"
    published="$stage/published"
    if [ -e "$destination" ] || [ -L "$destination" ]; then
        [ -d "$destination/Togle Native Dev.app" ] && [ ! -L "$destination" ] &&
            cmp -s "$published/archive.sha256" "$destination/archive.sha256" ||
            mac_release_fail "A different archive already occupies this Native Mac revision."
    else
        mv "$published" "$destination" || mac_release_fail "Could not publish the verified Native Mac app."
    fi
    printf '%s\n' "$destination/Togle Native Dev.app"
)
