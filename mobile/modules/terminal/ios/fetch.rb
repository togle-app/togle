# Fetches what the iPhone's terminal is built from and keeps it in the module's engine folder. `pod install` runs this
# through the podspec. It can also be run by itself: ruby ios/fetch.rb
require 'digest'
require 'fileutils'

module TogleTerminalEngine
  # The folder has the version in its name, so another version is fetched anew.
  FOLDER = 'engine/1.1.0'.freeze
  # The engine's two iPhone parts: for phones and for the simulator.
  PHONES = "#{FOLDER}/phones/ghostty-vt.xcframework".freeze
  ROOT = File.expand_path('..', __dir__)
  FILES = {
    # Ghostty's own release of its terminal engine for Apple devices, 17 MB.
    'ghostty-vt.xcframework.zip' => [
      'https://release.files.ghostty.org/libghostty-vt/1.1.0/ghostty-vt-1.1.0.xcframework.zip',
      'b5f38b438b152a9814ecb17b97b8303e61a56533613034f4486af4395def236a'
    ],
    # The icons many command-line tools print (Nerd Fonts 3.4.0), 3 MB.
    'SymbolsNerdFontMono-Regular.ttf' => [
      'https://github.com/ryanoasis/nerd-fonts/raw/v3.4.0/patched-fonts/NerdFontsSymbolsOnly/SymbolsNerdFontMono-Regular.ttf',
      'f0f624d9b474bea1662cf7e862d44aebe1ae1f6c7f9cb7a0ca5d0e5ac9561c60'
    ]
  }.freeze

  def self.fetch
    folder = File.join(ROOT, FOLDER)
    FileUtils.mkdir_p(folder)
    FILES.each do |name, (url, digest)|
      file = File.join(folder, name)
      next if File.exist?(file) && Digest::SHA256.file(file).hexdigest == digest

      puts "Fetching #{name}"
      ok = system('curl', '--fail', '--silent', '--show-error', '--location', '--retry', '3', '--output', file, url)
      raise "Could not fetch #{url}" unless ok

      found = Digest::SHA256.file(file).hexdigest
      unless found == digest
        File.delete(file)
        raise "#{name} has the digest #{found}. Expected #{digest}."
      end
      next unless name.end_with?('.zip')

      raise "Could not unpack #{name}" unless system('unzip', '-q', '-o', file, '-d', folder)
    end
    keep_phones(folder) unless File.exist?(File.join(ROOT, PHONES))
    FOLDER
  end

  # CocoaPods refuses a package whose parts name their library differently. The Mac's part does, and no app needs it.
  def self.keep_phones(folder)
    parts = %w[ios-arm64 ios-arm64-simulator].flat_map do |part|
      from = File.join(folder, 'ghostty-vt.xcframework', part)
      ['-library', File.join(from, 'libghostty-vt-fat.a'), '-headers', File.join(from, 'Headers')]
    end
    made = system('xcodebuild', '-create-xcframework', *parts, '-output', File.join(ROOT, PHONES))
    raise "Could not take the iPhone parts out of Ghostty's package" unless made
  end
end

TogleTerminalEngine.fetch if $PROGRAM_NAME == __FILE__
