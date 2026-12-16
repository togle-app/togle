require File.join(__dir__, 'ios', 'fetch.rb')

engine = TogleTerminalEngine.fetch

Pod::Spec.new do |s|
  s.name = 'TogleTerminal'
  s.version = '0.1.0'
  s.summary = "Togle's terminal view, drawn from Ghostty's terminal engine"
  s.homepage = 'https://github.com/togle-app/togle'
  s.license = { :type => 'MIT' }
  s.author = 'Togle'
  s.platforms = { :ios => '16.4' }
  s.swift_version = '5.9'
  s.source = { :git => 'https://github.com/togle-app/togle.git' }
  s.static_framework = true

  s.dependency 'ExpoModulesCore'
  s.source_files = 'ios/*.swift', 'core/*.{h,cpp}'
  s.public_header_files = 'core/terminal_core.h'
  s.vendored_frameworks = "#{engine}/ghostty-vt.xcframework"
  s.libraries = 'c++'
  s.pod_target_xcconfig = {
    'DEFINES_MODULE' => 'YES',
    'CLANG_CXX_LANGUAGE_STANDARD' => 'c++17',
    'GCC_PREPROCESSOR_DEFINITIONS' => '$(inherited) GHOSTTY_STATIC=1'
  }

  bundles = { 'TogleTerminalFonts' => "#{engine}/SymbolsNerdFontMono-Regular.ttf" }
  # Recorded terminals to try the view with. A build carries them only when it is asked to.
  bundles['TogleTerminalRecordings'] = 'recordings/terminal/*.json' if ENV['TOGLE_TERMINAL_TRIAL'] == '1'
  s.resource_bundles = bundles
end
