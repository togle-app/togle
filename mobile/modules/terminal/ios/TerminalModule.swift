import CoreText
import ExpoModulesCore
import UIKit

/// A terminal on the iPhone: Ghostty's engine behind a UIKit view, with the same functions as TerminalModule.kt on
/// Android. The view shows what the app writes to it and tells the app what the person types.
public final class TerminalModule: Module {
  public func definition() -> ModuleDefinition {
    Name("TogleTerminal")

    // The engine runs on every iPhone that the app supports.
    Constant("available") { true }
    Constant("tapToType") { true }

    // Recorded terminals to try the view with. Only a build made for the trial carries any.
    Constant("recordings") { Recordings.names }

    AsyncFunction("recording") { (name: String) -> String? in
      Recordings.read(name)
    }

    View(TerminalHost.self) {
      Events("onRequestInput", "onInput", "onGrid", "onTextSize", "onModifiersUsed", "onUnsafePaste")

      Prop("cols") { (view: TerminalHost, cols: Int) in
        view.terminal?.wantedCols = cols
      }
      Prop("rows") { (view: TerminalHost, rows: Int?) in
        view.terminal?.wantedRows = rows
      }
      Prop("typing") { (view: TerminalHost, typing: Bool) in
        view.terminal?.typing = typing
      }
      Prop("modifiers") { (view: TerminalHost, held: [String]) in
        view.terminal?.modifiers = heldKeys(held)
      }
      Prop("theme") { (view: TerminalHost, theme: TerminalTheme) in
        view.terminal?.setColors(
          foreground: theme.foreground, background: theme.background, cursor: theme.cursor,
          selection: theme.selection, palette: theme.palette, contrast: theme.contrast ?? 1)
      }
      OnViewDidUpdateProps { (view: TerminalHost) in
        view.terminal?.setNeedsLayout()
      }

      AsyncFunction("write") { (view: TerminalHost, text: String) -> Void in
        view.terminal?.write(text)
      }.runOnQueue(.main)
      AsyncFunction("show") { (view: TerminalHost, screen: String, compressed: Bool) -> Void in
        guard let words = compressed ? TerminalScreen.unpack(screen) : screen else {
          throw Exception(name: "ERR_TERMINAL_SCREEN", description: "This is not a terminal screen.")
        }
        view.terminal?.show(words)
      }.runOnQueue(.main)
      AsyncFunction("type") { (view: TerminalHost, text: String) -> Void in
        view.terminal?.enter(text)
      }.runOnQueue(.main)
      AsyncFunction("press") { (view: TerminalHost, key: String, held: [String]) -> Void in
        view.terminal?.press(key, held: heldKeys(held))
      }.runOnQueue(.main)
      AsyncFunction("paste") { (view: TerminalHost, confirmed: Bool) -> Void in
        view.terminal?.pasteText(confirmed: confirmed)
      }.runOnQueue(.main)
    }
  }
}

private func heldKeys(_ names: [String]) -> UInt32 {
  names.reduce(0) { bits, name in
    switch name {
    case "shift": return bits | UInt32(TOGLE_HELD_SHIFT)
    case "ctrl": return bits | UInt32(TOGLE_HELD_CTRL)
    case "alt": return bits | UInt32(TOGLE_HELD_ALT)
    default: return bits
    }
  }
}

/// The colours a terminal starts with, in Ghostty's own syntax.
struct TerminalTheme: Record {
  @Field var foreground: String?
  @Field var background: String?
  @Field var cursor: String?
  @Field var selection: String?
  /// The first of the 256 colours a program can name.
  @Field var palette: [String]?
  /// The least contrast each letter keeps with its background.
  @Field var contrast: Double?
}

/// The view the app places on its page.
final class TerminalHost: ExpoView {
  let onInput = EventDispatcher()
  let onGrid = EventDispatcher()
  let onTextSize = EventDispatcher()
  let onRequestInput = EventDispatcher()
  let onModifiersUsed = EventDispatcher()
  let onUnsafePaste = EventDispatcher()

  private(set) var terminal: TerminalView?

  required init(appContext: AppContext? = nil) {
    super.init(appContext: appContext)
    clipsToBounds = true
    guard let screen = TerminalScreen(symbols: symbolFont, makeFont: letterFont) else { return }
    let view = TerminalView(terminal: screen)
    view.frame = bounds
    view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    view.onInput = { [weak self] bytes in
      // A key can be more than text: base64 keeps every byte on its way to the computer.
      self?.onInput(["data": bytes.base64EncodedString(), "text": String(decoding: bytes, as: UTF8.self)])
    }
    view.onWheel = { [weak self] bytes in
      self?.onInput(["data": bytes.base64EncodedString(), "text": String(decoding: bytes, as: UTF8.self), "wheel": true])
    }
    view.onGrid = { [weak self] cols, rows in self?.onGrid(["cols": cols, "rows": rows]) }
    view.onTextSize = { [weak self] step in self?.onTextSize(["step": step]) }
    view.onRequestInput = { [weak self] in self?.onRequestInput() }
    view.onModifiersUsed = { [weak self] in self?.onModifiersUsed() }
    view.onUnsafePaste = { [weak self] in self?.onUnsafePaste() }
    addSubview(view)
    terminal = view
  }
}

/// The iPhone's own font of fixed width.
private func letterFont(size: CGFloat, bold: Bool, italic: Bool) -> CTFont {
  let upright = UIFont.monospacedSystemFont(ofSize: size, weight: bold ? .bold : .regular)
  let traits: UIFontDescriptor.SymbolicTraits = bold ? [.traitBold, .traitItalic] : [.traitItalic]
  guard italic, let slanted = upright.fontDescriptor.withSymbolicTraits(traits) else { return upright as CTFont }
  return UIFont(descriptor: slanted, size: size) as CTFont
}

/// The symbols of the Nerd Fonts, read once.
private let symbolFont: CTFont? = {
  guard let bundle = Bundle.part(named: "TogleTerminalFonts"),
    let url = bundle.url(forResource: "SymbolsNerdFontMono-Regular", withExtension: "ttf"),
    let data = CGDataProvider(url: url as CFURL), let font = CGFont(data)
  else { return nil }
  return CTFontCreateWithGraphicsFont(font, 12, nil, nil)
}()

private enum Recordings {
  private static let bundle = Bundle.part(named: "TogleTerminalRecordings")

  static var names: [String] {
    (bundle?.urls(forResourcesWithExtension: "json", subdirectory: nil) ?? [])
      .map { $0.deletingPathExtension().lastPathComponent }
      .sorted()
  }

  static func read(_ name: String) -> String? {
    guard let url = bundle?.url(forResource: name, withExtension: "json") else { return nil }
    return try? String(contentsOf: url, encoding: .utf8)
  }
}

extension Bundle {
  /// One of the module's own bundles. They sit in the app next to its code.
  fileprivate static func part(named name: String) -> Bundle? {
    Bundle.main.url(forResource: name, withExtension: "bundle").flatMap(Bundle.init(url:))
  }
}
