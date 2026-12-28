#!/bin/sh
set -eu

library=${1:?Pass the Ghostty 1.1.0 dylib built for this iOS target}
library=$(CDPATH='' cd -- "$(dirname -- "$library")" && pwd)/$(basename -- "$library")
device=${2:-}
mode=${3:-replay}
destination=${4:-simulator}
native=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
version=0.1
build_version=1
case "$destination" in
    simulator)
        sdk=iphonesimulator
        platform=IOSSIMULATOR
        supported=iPhoneSimulator
        target=aarch64-apple-ios-sim
        identity=-
        ;;
    device)
        sdk=iphoneos
        platform=IOS
        supported=iPhoneOS
        target=aarch64-apple-ios
        identity=${TOGLE_NATIVE_IOS_SIGN_IDENTITY:?Set the Apple Development signing identity}
        provision=${TOGLE_NATIVE_IOS_PROVISION:?Set the path to the Native Dev provisioning profile}
        test "$identity" != - && test -f "$provision"
        ;;
    distribution)
        if [ -n "$device" ] || [ "$mode" != workspace ]; then
            printf '%s\n' 'Distribution requires workspace mode and an empty device argument.' >&2
            exit 2
        fi
        sdk=iphoneos
        platform=IOS
        supported=iPhoneOS
        target=aarch64-apple-ios
        : "${TOGLE_NATIVE_IOS_SIGN_IDENTITY:?Set the installed Apple Distribution signing identity}"
        provision=${TOGLE_NATIVE_IOS_PROVISION:?Set the App Store Connect provisioning profile path}
        test -f "$provision"
        ;;
    *)
        printf '%s\n' 'Choose simulator, device or distribution as the destination.' >&2
        exit 2
        ;;
esac
read_dev_config() {
    ruby - "$1" <<'RUBY'
require 'base64'
require 'json'

names = {
  'TOGLE_NATIVE_ACCOUNT_URL' => 'TOGLE_DEV_ACCOUNT_URL',
  'TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY' => 'TOGLE_DEV_ACCOUNT_KEY',
  'TOGLE_NATIVE_RELAY_URL' => 'TOGLE_DEV_RELAY'
}
file = File.join(ARGV.fetch(0), '.env.dev')
file = File.join(ARGV.fetch(0), 'dist-dev/services.env') unless File.file?(file)
values = {}
if File.file?(file)
  File.foreach(file) do |line|
    setting = line.match(/^\s*([A-Z_]+)\s*=\s*(.*?)\s*$/)
    next unless setting && names.value?(setting[1])

    values[setting[1]] = setting[2].sub(/\A(["'])(.*)\1\z/, '\2')
  end
end
settings = names.map do |native_name, dev_name|
  [ENV[native_name], ENV[dev_name], values[dev_name]].map { |value| value.to_s.strip }
                                                   .find { |value| !value.empty? }
end
unless settings.all? { |value| value && !value.match?(/[\r\n]/) }
  abort 'Configure the Dev account URL, public key and relay in .env.dev before building the iOS workspace.'
end
key = settings[1]
unless key.match?(/\Asb_publishable_[A-Za-z0-9_-]+\z/)
  parts = key.split('.', -1)
  claims = begin
    JSON.parse(Base64.urlsafe_decode64(parts[1])) if parts.length == 3
  rescue ArgumentError, JSON::ParserError
    nil
  end
  abort 'Use the Dev account service publishable or anon key.' unless claims.is_a?(Hash) && claims['role'] == 'anon'
end
puts settings
RUBY
}

case "$mode" in
    replay)
        bundle=app.togle.native.dev.ios-replay
        display='Togle Native Replay'
        features=ios-simulator
        ;;
    workspace)
        bundle=app.togle.native.dev.ios
        display='Togle Native Dev'
        features=ios-simulator,workspace-client
        if [ "$destination" = distribution ]; then
            release_helper="$native/android-replay/ios-release.py"
            config=$(python3 "$release_helper" config)
            {
                IFS= read -r TOGLE_NATIVE_IOS_RELEASE_CHANNEL
                IFS= read -r bundle
                IFS= read -r display
                IFS= read -r version
                IFS= read -r build_version
                IFS= read -r TOGLE_NATIVE_ACCOUNT_URL
                IFS= read -r TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY
                IFS= read -r TOGLE_NATIVE_RELAY_URL
            } <<CONFIG
$config
CONFIG
            export TOGLE_NATIVE_IOS_RELEASE_CHANNEL
        else
            config=$(read_dev_config "$(dirname -- "$native")")
            {
                IFS= read -r TOGLE_NATIVE_ACCOUNT_URL
                IFS= read -r TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY
                IFS= read -r TOGLE_NATIVE_RELAY_URL
            } <<CONFIG
$config
CONFIG
        fi
        export TOGLE_NATIVE_ACCOUNT_URL TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY TOGLE_NATIVE_RELAY_URL
        ;;
    *)
        printf '%s\n' 'Choose replay or workspace.' >&2
        exit 2
        ;;
esac
if [ "$destination" != distribution ]; then
    unset TOGLE_NATIVE_IOS_RELEASE_CHANNEL
fi
cache=${CARGO_TARGET_DIR:-"$native/target"}
case "$cache" in
    /*) ;;
    *) cache="$(pwd)/$cache" ;;
esac
output="$cache/ios-$mode-$destination/$display.app"
if [ "$destination" = distribution ]; then
    channel=$TOGLE_NATIVE_IOS_RELEASE_CHANNEL
    release_parent="$cache/ios-release-$channel/$version"
    release_directory="$release_parent/$build_version"
    cache="$cache/ios-release-$channel/cargo"
    sdk_version=$(xcrun --sdk "$sdk" --show-sdk-version)
    xcode_version=$(xcodebuild -version | awk '/^Xcode / {print $2; exit}')
    sdk_major=${sdk_version%%.*}
    xcode_major=${xcode_version%%.*}
    case "$sdk_major:$xcode_major" in
        :*|*:|*[!0-9:]*) printf '%s\n' 'Could not identify the iOS SDK and Xcode versions.' >&2; exit 2 ;;
    esac
    if [ "$sdk_major" -lt 26 ] || [ "$xcode_major" -lt 26 ]; then
        printf '%s\n' 'Distribution requires Xcode 26 or newer and the iOS 26 or newer SDK.' >&2
        exit 2
    fi
    mkdir -p "$release_parent"
    signing="$release_parent/.$build_version.lock"
    if ! mkdir -m 700 "$signing"; then
        printf '%s\n' 'This iOS distribution output is already locked.' >&2
        exit 2
    fi
    staging=''
    cleanup_distribution() {
        if [ -n "$staging" ]; then rm -rf -- "$staging"; fi
        rm -f "$signing/profile.plist" "$signing/entitlements.plist" "$signing/identities" "$signing/embedded.mobileprovision"
        rmdir "$signing"
    }
    trap cleanup_distribution EXIT
    trap 'exit 2' HUP INT TERM
    if [ -e "$release_directory" ] || [ -L "$release_directory" ]; then
        printf '%s\n' 'The distribution output already exists. Choose a new output directory or build string.' >&2
        exit 2
    fi
    staging=$(mktemp -d "$release_parent/.$build_version.XXXXXXXX")
    output="$staging/$display.app"
    cp "$provision" "$signing/embedded.mobileprovision"
    /usr/bin/security cms -D -i "$signing/embedded.mobileprovision" -o "$signing/profile.plist"
    /usr/bin/security find-identity -v -p codesigning >"$signing/identities"
    identity=$(python3 "$release_helper" profile "$signing/profile.plist" "$signing/identities" \
        "$bundle" "$signing/entitlements.plist")
fi
framework="$output/Frameworks/GhosttyVT.framework"

xcrun --sdk "$sdk" vtool -arch arm64 -show-build "$library" |
    grep -Eq "^[[:space:]]*platform[[:space:]]+$platform[[:space:]]*$"
(
    cd "$native"
    if [ "$destination" = distribution ]; then
        SDKROOT=$(xcrun --sdk "$sdk" --show-sdk-path)
        export SDKROOT
        export IPHONEOS_DEPLOYMENT_TARGET=15.0
    fi
    set -- --locked --release -p togle-native-android-replay --features "$features" \
        --bin togle-native-ios-replay --target "$target" --target-dir "$cache"
    if [ "$destination" = simulator ] && [ "$mode" = workspace ]; then
        # Simulator reads Keychain entitlements from the executable's Mach-O
        # sections. Keep this simulated app ID stable across Dev upgrades.
        app_id="TOGLEDEV01.$bundle"
        signing="$cache/$target/$app_id"
        mkdir -p "$signing"
        cat >"$signing/entitlements.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>application-identifier</key><string>$app_id</string>
    <key>keychain-access-groups</key><array><string>$app_id</string></array>
</dict></plist>
PLIST
        /usr/bin/derq query -f xml -i "$signing/entitlements.plist" -o "$signing/entitlements.der" --raw
        cargo rustc "$@" -- \
            -C "link-arg=-Wl,-sectcreate,__TEXT,__entitlements" -C link-arg=-Xlinker -C "link-arg=$signing/entitlements.plist" \
            -C "link-arg=-Wl,-sectcreate,__TEXT,__ents_der" -C link-arg=-Xlinker -C "link-arg=$signing/entitlements.der"
    else
        cargo build "$@"
    fi
)
mkdir -p "$framework"
cp "$cache/$target/release/togle-native-ios-replay" "$output/TogleNativeReplay"
cp "$library" "$framework/GhosttyVT"
xcrun --sdk "$sdk" install_name_tool -id @rpath/GhosttyVT.framework/GhosttyVT "$framework/GhosttyVT"
cat >"$framework/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>app.togle.native.ghostty-vt</string>
    <key>CFBundleExecutable</key><string>GhosttyVT</string>
    <key>CFBundlePackageType</key><string>FMWK</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>CFBundleShortVersionString</key><string>1.1.0</string>
    <key>CFBundleSupportedPlatforms</key><array><string>$supported</string></array>
    <key>MinimumOSVersion</key><string>15.0</string>
</dict>
</plist>
PLIST
cat >"$output/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>$bundle</string>
    <key>CFBundleExecutable</key><string>TogleNativeReplay</string>
    <key>CFBundleDisplayName</key><string>$display</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleVersion</key><string>$build_version</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleSupportedPlatforms</key><array><string>$supported</string></array>
    <key>MinimumOSVersion</key><string>15.0</string>
    <key>UIDeviceFamily</key><array><integer>1</integer></array>
    <key>UISupportedInterfaceOrientations</key><array><string>UIInterfaceOrientationPortrait</string></array>
    <key>UILaunchScreen</key><dict/>
    <key>UIApplicationSceneManifest</key>
    <dict>
        <key>UIApplicationSupportsMultipleScenes</key><false/>
        <key>UISceneConfigurations</key>
        <dict>
            <key>UIWindowSceneSessionRoleApplication</key>
            <array>
                <dict>
                    <key>UISceneConfigurationName</key><string>Default Configuration</string>
                </dict>
            </array>
        </dict>
    </dict>
</dict>
</plist>
PLIST
# An iPhone takes its icon from a compiled catalog.
xcrun actool "$native/android-replay/ios/Images.xcassets" --compile "$output" --app-icon AppIcon \
    --platform "$sdk" --target-device iphone --minimum-deployment-target 15.0 \
    --output-partial-info-plist "$cache/$target/release/icon.plist" \
    --output-format human-readable-text --errors --warnings
(cd "$cache/$target/release" && /usr/libexec/PlistBuddy -c 'Merge icon.plist' "$output/Info.plist")
/usr/bin/plutil -lint "$output/Info.plist"
/usr/bin/plutil -lint "$framework/Info.plist"
/usr/bin/codesign --force --sign "$identity" "$framework"
if [ "$destination" = distribution ]; then
    cp "$signing/embedded.mobileprovision" "$output/embedded.mobileprovision"
    /usr/bin/codesign --force --sign "$identity" --generate-entitlement-der \
        --entitlements "$signing/entitlements.plist" "$output"
elif [ "$destination" = device ]; then
    signing=$(mktemp -d)
    trap 'rm -f "$signing/profile.plist" "$signing/entitlements.plist"; rmdir "$signing"' EXIT
    /usr/bin/security cms -D -i "$provision" -o "$signing/profile.plist"
    /usr/bin/plutil -extract ProvisionedDevices xml1 -o /dev/null "$signing/profile.plist"
    app_id=$(/usr/libexec/PlistBuddy -c 'Print Entitlements:application-identifier' "$signing/profile.plist")
    team=$(/usr/libexec/PlistBuddy -c 'Print Entitlements:com.apple.developer.team-identifier' "$signing/profile.plist")
    case "$app_id" in
        *."$bundle") ;;
        *) printf '%s\n' "Use a provisioning profile for $bundle." >&2; exit 2 ;;
    esac
    prefix=${app_id%."$bundle"}
    case "$prefix:$team" in
        :*|*:|*[!A-Z0-9:]*) printf '%s\n' 'The provisioning profile has an invalid team identifier.' >&2; exit 2 ;;
    esac
    test "$(/usr/libexec/PlistBuddy -c 'Print Entitlements:get-task-allow' "$signing/profile.plist")" = true
    cat >"$signing/entitlements.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>application-identifier</key><string>$app_id</string>
    <key>com.apple.developer.team-identifier</key><string>$team</string>
    <key>get-task-allow</key><true/>
    <key>keychain-access-groups</key><array><string>$app_id</string></array>
</dict>
</plist>
PLIST
    cp "$provision" "$output/embedded.mobileprovision"
    /usr/bin/codesign --force --sign "$identity" --entitlements "$signing/entitlements.plist" "$output"
else
    /usr/bin/codesign --force --sign "$identity" "$output"
fi
/usr/bin/codesign --verify --deep --strict "$output"
if [ "$destination" = distribution ]; then
    if [ -e "$release_directory" ] || [ -L "$release_directory" ]; then
        printf '%s\n' 'The distribution output already exists.' >&2
        exit 2
    fi
    mv "$staging" "$release_directory"
    staging=''
    output="$release_directory/$display.app"
elif [ -n "$device" ]; then
    if [ "$destination" = device ]; then
        xcrun devicectl device install app --device "$device" "$output"
        xcrun devicectl device process launch --device "$device" "$bundle"
    else
        xcrun simctl install "$device" "$output"
        xcrun simctl launch "$device" "$bundle"
    fi
fi
printf '%s\n' "$output"
