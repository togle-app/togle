// Draws each recorded terminal into a picture, the way an iPhone shows it. It needs a Mac, and neither a phone nor the
// app: ios/check/draw.sh builds and runs it.
import AppKit
import CoreText
import ImageIO
import UniformTypeIdentifiers

let width: CGFloat = 377
let scale: CGFloat = 3

func fail(_ message: String) -> Never {
  print("FAILED: \(message)")
  exit(1)
}

func font(size: CGFloat, bold: Bool, italic: Bool) -> CTFont {
  let upright = NSFont.monospacedSystemFont(ofSize: size, weight: bold ? .bold : .regular)
  guard italic else { return upright as CTFont }
  return NSFontManager.shared.convert(upright, toHaveTrait: .italicFontMask) as CTFont
}

func symbols(at path: String) -> CTFont? {
  guard let data = CGDataProvider(url: URL(fileURLWithPath: path) as CFURL), let font = CGFont(data) else { return nil }
  return CTFontCreateWithGraphicsFont(font, 12, nil, nil)
}

// The light terminal's colours (src/shared/terminal-colors.ts).
let lightNamed = ["#161a24", "#b92d2d", "#08735c", "#8a5604", "#2f43c9", "#a02ca0", "#0a7083", "#586076",
  "#5f6781", "#c03333", "#0a7a62", "#8f5a05", "#4350cf", "#b03db0", "#087489", "#0b0e15"]

func terminal(_ text: String, cols: Int, rows: Int, symbols: CTFont?, light: Bool = false) -> TerminalScreen {
  guard let screen = TerminalScreen(symbols: symbols, makeFont: font) else { fail("no terminal") }
  if light {
    screen.setColors(foreground: "#161a24", background: "#eef0f5", cursor: "#161a24", selection: "#c5ccf8")
    screen.setPalette(lightNamed)
    screen.setContrast(4.5)
  } else {
    screen.setColors(foreground: "#e6e8ee", background: "#0f1217", cursor: "#e6e8ee", selection: "#3b4a6b")
  }
  guard screen.fit(width: width, height: 640, cols: cols, rows: rows, scale: scale) else { fail("no grid") }
  screen.write(text)
  screen.read()
  if screen.cols != cols || screen.rows != rows { fail("the grid is \(screen.cols) by \(screen.rows)") }
  return screen
}

// A program has to own both the alternate screen and mouse reporting before
// a swipe can become input. The phone uses cell coordinates from the gesture.
do {
  let screen = terminal("shell", cols: 52, rows: 28, symbols: nil)
  let point: TerminalScreen.Place = (col: 11, row: 8)
  if screen.wantsWheel || !screen.wheel(up: true, at: point).isEmpty { fail("wheel sent to a shell") }
  screen.write("\u{1b}[?1049h")
  if screen.wantsWheel { fail("wheel sent without mouse tracking") }
  screen.write("\u{1b}[?1003h\u{1b}[?1006h")
  if !screen.wantsWheel { fail("missing alternate screen wheel") }
  for (up, button) in [(true, 64), (false, 65)] {
    let encoded = screen.wheel(up: up, at: point)
    if encoded != Data("\u{1b}[<\(button);12;9M".utf8) { fail("wrong wheel direction or cell") }
  }
  screen.write("\u{1b}[?1049l")
  if screen.wantsWheel { fail("wheel sent after leaving the alternate screen") }
}

/// Draws the last page, and then the first one when there is a history.
func draw(_ text: String, cols: Int, rows: Int, symbols: CTFont?, to path: String, light: Bool = false) {
  let screen = terminal(text, cols: cols, rows: rows, symbols: symbols, light: light)
  save(screen, to: path + ".png")
  checkEnd(of: screen)
  if screen.totalRows > screen.rows {
    screen.scroll(to: 0)
    screen.read()
    if screen.firstRow != 0 { fail("the first page starts at row \(screen.firstRow)") }
    if screen.selectWord(at: (col: 13, row: 0)) { screen.read() }
    print("selected: \(screen.selectedText)")
    save(screen, to: path + "-start.png")
  }
}

func picture(of screen: TerminalScreen) -> CGContext {
  let size = CGSize(width: width, height: CGFloat(screen.rows) * screen.cell.height)
  guard
    let context = CGContext(
      data: nil, width: Int(size.width * scale), height: Int(size.height * scale), bitsPerComponent: 8, bytesPerRow: 0,
      space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
  else { fail("no picture") }
  // As on a phone: the origin is the top left corner and y runs down.
  context.translateBy(x: 0, y: size.height * scale)
  context.scaleBy(x: scale, y: -scale)
  screen.draw(in: context, size: size, top: 0)
  screen.drawCursor(.outline, in: context, top: 0)
  return context
}

func save(_ screen: TerminalScreen, to path: String) {
  let file = URL(fileURLWithPath: path) as CFURL
  guard let image = picture(of: screen).makeImage(),
    let out = CGImageDestinationCreateWithURL(file, UTType.png.identifier as CFString, 1, nil)
  else { fail("no file") }
  CGImageDestinationAddImage(out, image, nil)
  if !CGImageDestinationFinalize(out) { fail("could not write \(path)") }
}

/// At the end of the page, a short view shows the last row that is written on. A tall one starts with the program's own
/// page: the engine has no rows at hand from above it, and there would be a gap.
func checkEnd(of screen: TerminalScreen) {
  let own = screen.totalRows - screen.rows
  for tall in [5, screen.usedRows - 1, screen.usedRows, screen.rows + 5] {
    let view = CGFloat(tall) * screen.cell.height
    let top = Int(((screen.pageHeight(in: view) - view) / screen.cell.height).rounded())
    if top != own + max(0, screen.usedRows - tall) { fail("a view of \(tall) rows starts at row \(top)") }
  }
}

/// Every letter stands in its own cell, whatever was drawn before it.
func checkPlaces(symbols: CTFont?) {
  let plain = pixels("   ok\r\n   ok", from: 3, symbols: symbols)
  for before in ["●  ", "…  ", "’  ", "\u{F09B}  ", "文 ", "🙂 "]
  where pixels("\(before)ok\r\n   ok", from: 3, symbols: symbols) != plain {
    fail("\(before)moves the letters after it")
  }
}

/// A whole screen leaves nothing of the one before it, nor of the colours that its program set.
func checkShow(symbols: CTFont?) {
  let old = "\u{1B}]10;#00ff00\u{7}\u{1B}]11;#ff0000\u{7}\u{1B}]12;#0000ff\u{7}" + String(repeating: "old\r\n", count: 9)
  let screen = terminal(old + "\u{1B}[?1049h\u{1B}[41mold", cols: 20, rows: 2, symbols: symbols)
  screen.show("new\r\nscreen")
  screen.read()
  if screen.totalRows != screen.rows { fail("a new screen keeps the old history") }
  if pixels(of: screen) != pixels("new\r\nscreen", symbols: symbols) { fail("a new screen shows something of the old one") }
}

/// On a light screen a pale colour that a program picks itself is made readable, and the named colours are the light ones.
func checkLight(symbols: CTFont?) {
  // The same line twice, so that the middle of a cell is the same whichever way up the picture's rows are kept.
  let line = "\u{1B}[38;2;240;240;240m██\u{1B}[0m\u{1B}[31m██\u{1B}[0m"
  let screen = terminal(line + "\r\n" + line, cols: 20, rows: 2, symbols: symbols, light: true)
  let context = picture(of: screen)
  let bytes = UnsafeRawBufferPointer(start: context.data, count: context.bytesPerRow * context.height)
  func color(at col: Int) -> (Double, Double, Double) {
    let x = Int((CGFloat(col) + 0.5) * screen.cell.width * scale), y = Int(0.5 * screen.cell.height * scale)
    let at = y * context.bytesPerRow + x * 4
    return (Double(bytes[at]), Double(bytes[at + 1]), Double(bytes[at + 2]))
  }
  func luminance(_ rgb: (Double, Double, Double)) -> Double {
    let linear = { (c: Double) in c / 255 <= 0.04045 ? c / 255 / 12.92 : pow((c / 255 + 0.055) / 1.055, 2.4) }
    return 0.2126 * linear(rgb.0) + 0.7152 * linear(rgb.1) + 0.0722 * linear(rgb.2)
  }
  let page = luminance((238, 240, 245)), pale = luminance(color(at: 0))
  if (page + 0.05) / (pale + 0.05) < 4.4 { fail("a pale colour stays pale on a light screen") }
  let red = color(at: 2)
  if abs(red.0 - 185) > 3 || abs(red.1 - 45) > 3 || abs(red.2 - 45) > 3 { fail("red is not the light terminal's red: \(red)") }
}

func pixels(_ text: String, from col: Int = 0, symbols: CTFont?) -> [UInt8] {
  pixels(of: terminal(text, cols: 20, rows: 2, symbols: symbols), from: col)
}

/// The pixels of a small terminal, from a column on.
func pixels(of screen: TerminalScreen, from col: Int = 0) -> [UInt8] {
  let context = picture(of: screen)
  let left = Int((CGFloat(col) * screen.cell.width * scale).rounded(.up))
  let bytes = UnsafeRawBufferPointer(start: context.data, count: context.bytesPerRow * context.height)
  return (0..<context.height).flatMap { row in
    bytes[(row * context.bytesPerRow + left * 4)..<(row * context.bytesPerRow + context.width * 4)]
  }
}

func printed(_ frames: Any?) -> String {
  (frames as? [[Any]] ?? []).compactMap { $0.last as? String }.joined()
}

let arguments = CommandLine.arguments
guard arguments.count == 4 else { fail("draw <folder of recordings> <symbol font> <folder for pictures>") }
let icons = symbols(at: arguments[2])
if icons == nil { fail("no symbol font") }
checkPlaces(symbols: icons)
checkShow(symbols: icons)
checkLight(symbols: icons)
// What Node's deflateRawSync makes of a short screen, as a computer sends one.
let packed = "k442zC1KTUyptJOONshVeDRnssKzae1P105X0B0FRIcAAA=="
if TerminalScreen.unpack(packed) != "\u{1B}[1mready>\u{1B}[0m ✓ 文字 " + String(repeating: "-", count: 300) { fail("a compressed screen") }
if TerminalScreen.unpack("bm90IGEgc2NyZWVu") != nil { fail("what is no screen is taken for one") }
for name in try FileManager.default.contentsOfDirectory(atPath: arguments[1]).sorted() where name.hasSuffix(".json") {
  let data = try Data(contentsOf: URL(fileURLWithPath: arguments[1] + "/" + name))
  guard let recording = try JSONSerialization.jsonObject(with: data) as? [String: Any],
    let cols = recording["cols"] as? Int, let rows = recording["rows"] as? Int
  else { fail(name) }
  let start = Date()
  let path = arguments[3] + "/" + name.replacingOccurrences(of: ".json", with: "")
  let answers = recording["answers"] as? [String: Any]
  draw(printed(recording["play"]), cols: cols, rows: rows, symbols: icons, to: path)
  draw(printed(recording["play"]), cols: cols, rows: rows, symbols: icons, to: path + "-light", light: true)
  for (answer, frames) in answers ?? [:] {
    draw(printed(recording["play"]) + printed(frames), cols: cols, rows: rows, symbols: icons, to: "\(path)-\(answer)")
  }
  print("\(name): \(Int(Date().timeIntervalSince(start) * 1000)) ms")
}

// Characters that a font alone gets wrong: frames, blocks, player symbols, icons, wide characters and accents.
let sample = [
  "\u{1B}[1mbold\u{1B}[0m \u{1B}[3mitalic\u{1B}[0m \u{1B}[2mfaint\u{1B}[0m \u{1B}[4munder\u{1B}[0m \u{1B}[9mstruck\u{1B}[0m \u{1B}[7mreverse\u{1B}[0m",
  "╭──────┬──────╮ ┏━━━━┳━━━━┓ ┌┄┄┄┄┐",
  "│ text │ 文字 │ ┃ ab ┃ cd ┃ ┆ ╌╌ ┆",
  "├──────┼──────┤ ┣━━━━╋━━━━┫ ├────┤",
  "╰──────┴──────╯ ┗━━━━┻━━━━┛ └────┘",
  "▁▂▃▄▅▆▇█ ▉▊▋▌▍▎▏ ░▒▓█ ▖▗▘▙▚▛▜▝▞▟",
  "⏴ ⏵ ⏶ ⏷ ⏸ ⏹ ⏺  ✔ ✘ ✻ ✽ ❯ ● ◐ ⎿ ℹ ▶ ➜ ← ↓",
  "\u{E0B0} \u{E0A0} \u{F121} \u{F09B}  é ñ ü  🙂 🚀  a\u{0301}  한국어",
].joined(separator: "\r\n")
draw(sample, cols: 40, rows: 10, symbols: icons, to: arguments[3] + "/characters")
draw(sample, cols: 40, rows: 10, symbols: icons, to: arguments[3] + "/characters-light", light: true)
print("all drawn")
