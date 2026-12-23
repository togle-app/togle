# Fetches Ghostty's own release of its terminal engine for Apple devices, 17 MB.
# Usage: ruby native/ghostty/fetch-apple.rb <folder>
# The folder then has ghostty-vt.xcframework with the parts for Mac and iPhone.
require 'digest'
require 'fileutils'

URL = 'https://release.files.ghostty.org/libghostty-vt/1.1.0/ghostty-vt-1.1.0.xcframework.zip'.freeze
DIGEST = 'b5f38b438b152a9814ecb17b97b8303e61a56533613034f4486af4395def236a'.freeze

folder = ARGV[0] or abort 'Pass the folder for the engine.'
FileUtils.mkdir_p(folder)
archive = File.join(folder, 'ghostty-vt.xcframework.zip')
unless File.exist?(archive) && Digest::SHA256.file(archive).hexdigest == DIGEST
  puts 'Fetching Ghostty 1.1.0'
  ok = system('curl', '--fail', '--silent', '--show-error', '--location', '--retry', '3', '--output', archive, URL)
  abort "Could not fetch #{URL}" unless ok

  found = Digest::SHA256.file(archive).hexdigest
  unless found == DIGEST
    File.delete(archive)
    abort "The engine has the digest #{found}. Expected #{DIGEST}."
  end
end
abort "Could not unpack #{archive}" unless system('unzip', '-q', '-o', archive, '-d', folder)
