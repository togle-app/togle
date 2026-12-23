// Optional one-time build for the Android 9 x86_64 runtime in LDPlayer 9.
// This uses the exact Ghostty version pinned in mobile/modules/terminal/android/build.gradle.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { parseEnv } from 'node:util'

if (process.platform !== 'win32' || process.arch !== 'x64') throw Error('Use a Windows x64 development machine.')
const root = resolve(import.meta.dirname, '..')
const dir = join(root, 'dist-dev/tools/terminal-android-28')
const tools = join(root, 'dist-dev/tools.env')
const settings = existsSync(tools) ? parseEnv(readFileSync(tools, 'utf8')) : {}
const sdk = process.env.ANDROID_HOME || settings.ANDROID_HOME || process.env.ANDROID_SDK_ROOT
const ndk = process.env.ANDROID_NDK_HOME || (sdk && join(sdk, 'ndk', '27.1.12297006'))
if (!ndk || !existsSync(join(ndk, 'source.properties'))) throw Error('Install Android NDK 27.1.12297006 in your Dev SDK first.')
const commit = 'b0947378349eff70f7030dda0e6d022fae1e6fbd'
const gradle = readFileSync(join(root, 'mobile/modules/terminal/android/build.gradle'), 'utf8')
if (!gradle.includes('libghostty-vt-android-' + commit.slice(0, 12) + '-r')) throw Error('Update the Dev engine pin to match the Android bridge.')

mkdirSync(dir, { recursive: true })
const work = mkdtempSync(join(dir, 'build-'))
const zig = join(work, 'zig-x86_64-windows-0.15.2', 'zig.exe')
const cwd = join(work, 'ghostty')
mkdirSync(cwd)
const env = { ...process.env, ANDROID_NDK_HOME: ndk, ZIG_GLOBAL_CACHE_DIR: join(dir, 'zig-cache') }
const run = (file, args) => execFileSync(file, args, { env, cwd, stdio: 'inherit', windowsHide: true })

function verified(name, url, sha256) {
  const archive = join(dir, name)
  if (!existsSync(archive)) run('curl.exe', ['--proto', '=https', '-fsSL', '--retry', '2', '-o', archive, url])
  if (createHash('sha256').update(readFileSync(archive)).digest('hex') !== sha256)
    throw Error('Check the download of ' + name + ' before continuing.')
  return archive
}
const zip = verified('zig.zip', 'https://ziglang.org/download/0.15.2/zig-x86_64-windows-0.15.2.zip',
  '3a0ed1e8799a2f8ce2a6e6290a9ff22e6906f8227865911fb7ddedc3cc14cb0c')
const source = verified('ghostty.tar.gz', 'https://codeload.github.com/ghostty-org/ghostty/tar.gz/' + commit,
  '88b4ed23c7bda897e5e4fa2b1419912aab46e9d2b4ee8f4d2cd3503ff332e539')
run('tar.exe', ['-xf', zip, '-C', work])
// The source has a documentation symlink that requires elevated privileges on some Windows hosts.
run('tar.exe', ['-xzf', source, '-C', cwd, '--strip-components', '1', '--exclude', '*/CLAUDE.md'])

// Build only the VT library and Unicode tables. Desktop-only dependencies require Unix symlinks.
const read = name => readFileSync(join(cwd, name), 'utf8')
const write = (name, text) => writeFileSync(join(cwd, name), text)
function take(text, start, end) {
  const first = text.indexOf(start)
  const last = text.indexOf(end, first + start.length)
  if (first < 0 || last < 0) throw Error('Check the pinned Ghostty build scripts.')
  return text.slice(first, last)
}
const zon = read('build.zig.zon')
const build = read('build.zig')
write('build.zig.zon', take(zon, '.{', '        // Zig libs') +
  take(zon, '        .uucode =', '        .zig_wayland') + take(zon, '        .apple_sdk =', '        .iterm2_themes') + '    },\n}\n')
write('build.zig', take(build, 'const std', '    const test_filters') +
  take(build, '    // Ghostty dependencies', '    // All our steps') +
  take(build, '    // libghostty-vt static lib', '    // libghostty-vt xcframework') + '}\n')

// All JNI calls run on the UI thread. Use bionic's allocator and avoid native ELF TLS (Android 10+).
const lib = 'src/build/GhosttyLibVt.zig'
write(lib, read(lib).replace('lib.root_module.pic = true;', '$&\n        lib.root_module.link_libc = true;\n        lib.root_module.single_threaded = true;'))
run(zig, ['build', '-fsys=zlib', '-Demit-lib-vt', '-Dtarget=x86_64-linux-android', '-Dsimd=false',
  '-Doptimize=ReleaseFast', '--prefix', 'out-x86_64', '-j4'])
const archive = join(cwd, 'out-x86_64/lib/libghostty-vt.a')
const nm = join(ndk, 'toolchains/llvm/prebuilt/windows-x86_64/bin/llvm-nm.exe')
const imports = execFileSync(nm, ['-u', archive], { encoding: 'utf8', windowsHide: true })
if (imports.includes('__tls_get_addr')) throw Error('The library still needs native ELF TLS.')
copyFileSync(archive, join(dir, 'libghostty-vt.a'))
console.log('Dev x86_64 terminal ready. Rebuild with npm run dev:android.')
