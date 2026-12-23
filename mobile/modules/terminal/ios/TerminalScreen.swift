import Compression
import CoreGraphics
import CoreText
import Foundation

/// A terminal as it looks: the rows that Ghostty's engine reports, how large a cell is, and how it is all drawn.
///
/// The grid is the program's. The app says how many columns it has and, when it knows, how many rows. The text is sized
/// so that the columns fill the width.
///
/// Nothing here needs UIKit, so that a Mac can draw a terminal into a picture. TerminalView puts it on the phone.
final class TerminalScreen {
  struct Line {
    var cells: [TogleTerminalCell] = []
    var text: [UniChar] = []
    var selection: ClosedRange<Int>?
    var used = false
  }

  /// A font of fixed width in a size, bold or slanted.
  typealias FontMaker = (_ size: CGFloat, _ bold: Bool, _ italic: Bool) -> CTFont

  private let engine: OpaquePointer
  private let makeFont: FontMaker
  /// Icons of the Nerd Fonts, which many command-line tools print. The phone's fonts lack them.
  private let symbols: CTFont?

  private(set) var cols = 0
  private(set) var rows = 0
  private(set) var cell = CGSize(width: 1, height: 1)
  private(set) var lines: [Line] = []
  private(set) var frame = TogleTerminalFrame()
  /// The first row that the engine shows, counted from the start of the history, and the rows there are in all.
  private(set) var firstRow = 0
  private(set) var totalRows = 0
  /// How many rows of the last page are written on. The rest of it is empty.
  private(set) var usedRows = 0

  private var scale: CGFloat = 1
  private var fonts: [CTFont] = []
  private var glyphs: [[UniChar: CGGlyph]] = []
  private var symbolFont: CTFont?
  private var ascent: CGFloat = 0
  private var colors: [UInt32: CGColor] = [:]

  init?(symbols: CTFont?, makeFont: @escaping FontMaker) {
    guard let engine = togle_terminal_new(80, 24) else { return nil }
    self.engine = engine
    self.symbols = symbols
    self.makeFont = makeFont
  }

  deinit {
    togle_terminal_free(engine)
  }

  // MARK: - Output and input

  func write(_ text: String) {
    var text = text
    text.withUTF8 { bytes in
      togle_terminal_write(engine, bytes.baseAddress, bytes.count)
    }
  }

  /// A whole screen in place of what is here. A full reset alone keeps the colours that a program set for text,
  /// background and cursor, so those go back to the view's own.
  func show(_ screen: String) {
    write("\u{1B}c\u{1B}]110\u{7}\u{1B}]111\u{7}\u{1B}]112\u{7}" + screen)
  }

  /// The text of a whole screen as a computer sends it: base64 of a raw deflate stream.
  static func unpack(_ packed: String) -> String? {
    guard let data = Data(base64Encoded: packed) else { return nil }
    let bytes = [UInt8](data)
    var screen = [UInt8](repeating: 0, count: screenBytes + 1)
    let length = compression_decode_buffer(&screen, screen.count, bytes, bytes.count, nil, COMPRESSION_ZLIB)
    return length > 0 && length <= screenBytes ? String(decoding: screen[..<length], as: UTF8.self) : nil
  }

  /// No screen that a computer sends is larger (TERMINAL_SCREEN_BYTES in src/shared/remote-terminal.ts).
  private static let screenBytes = 384 * 1024

  /// Colours in Ghostty's own syntax, such as "#0f1217".
  func setColors(foreground: String?, background: String?, cursor: String?, selection: String?) {
    withText(foreground) { foreground in
      withText(background) { background in
        withText(cursor) { cursor in
          withText(selection) { selection in
            togle_terminal_set_colors(engine, foreground, background, cursor, selection)
          }
        }
      }
    }
  }

  /// The first of the 256 colours a program can name, in the same syntax. None goes back to the engine's own.
  func setPalette(_ colors: [String]?) {
    guard let colors, !colors.isEmpty else { return togle_terminal_set_palette(engine, nil, 0) }
    let copies = colors.map { strdup($0) }
    defer { copies.forEach { free($0) } }
    let names = copies.map { UnsafePointer<CChar>($0) }
    names.withUnsafeBufferPointer { togle_terminal_set_palette(engine, $0.baseAddress, $0.count) }
  }

  /// The least contrast each letter keeps with its background, as WCAG counts it. 1 leaves every colour as it is drawn.
  func setContrast(_ ratio: Double) {
    togle_terminal_set_contrast(engine, ratio)
  }

  /// The bytes a named key sends, or one character with Ctrl or Alt held.
  func key(_ name: String, held: UInt32) -> Data {
    collect { out, capacity in
      name.withCString { togle_terminal_key(engine, $0, held, out, capacity) }
    }
  }

  func isSafeToPaste(_ text: String) -> Bool {
    text.withCString { togle_terminal_paste_is_safe(engine, $0, text.utf8.count) }
  }

  func paste(_ text: String) -> Data {
    collect { out, capacity in
      text.withCString { togle_terminal_paste(engine, $0, text.utf8.count, out, capacity) }
    }
  }

  /// Asks for the length first, then for the bytes.
  private func collect(_ read: (UnsafeMutablePointer<UInt8>?, Int) -> Int) -> Data {
    let length = read(nil, 0)
    guard length > 0 else { return Data() }
    var bytes = [UInt8](repeating: 0, count: length)
    let written = bytes.withUnsafeMutableBufferPointer { read($0.baseAddress, $0.count) }
    return Data(bytes.prefix(min(written, length)))
  }

  private func withText(_ text: String?, _ body: (UnsafePointer<CChar>?) -> Void) {
    if let text {
      text.withCString { body($0) }
    } else {
      body(nil)
    }
  }

  // MARK: - The grid

  /// Takes over a grid and sizes the text to the width. Without rows it has as many as fit. Says whether the grid is
  /// another one now.
  func fit(width: CGFloat, height: CGFloat, cols wantedCols: Int, rows wantedRows: Int?, scale: CGFloat) -> Bool {
    let newCols = min(max(wantedCols, 2), 500)
    let cellWidth = width / CGFloat(newCols)
    if cellWidth != cell.width || scale != self.scale || fonts.isEmpty {
      self.scale = scale
      sizeText(to: cellWidth)
    }
    let newRows = min(max(wantedRows ?? Int(height / cell.height), 2), 500)
    let changed = newCols != cols || newRows != rows
    cols = newCols
    rows = newRows
    if changed {
      lines = Array(repeating: Line(), count: rows)
      togle_terminal_resize(
        engine, UInt16(cols), UInt16(rows), UInt32(max(1, (cell.width * scale).rounded())),
        UInt32((cell.height * scale).rounded()))
    }
    return changed
  }

  /// Sizes the text so that a character is as wide as a cell.
  private func sizeText(to width: CGFloat) {
    let trial = makeFont(100, false, false)
    var glyph = CGGlyph()
    var letter = UniChar(UInt8(ascii: "M"))
    _ = CTFontGetGlyphsForCharacters(trial, &letter, &glyph, 1)
    let advance = CTFontGetAdvancesForGlyphs(trial, .horizontal, &glyph, nil, 1)
    let size = advance > 0 ? 100 * width / CGFloat(advance) : width * 1.6
    fonts = [(false, false), (true, false), (false, true), (true, true)].map { makeFont(size, $0.0, $0.1) }
    glyphs = Array(repeating: [:], count: fonts.count)
    symbolFont = symbols.map { CTFontCreateCopyWithAttributes($0, size, nil, nil) }
    ascent = CTFontGetAscent(fonts[0])
    // A whole number of pixels, so that the rows meet.
    let height = ((ascent + CTFontGetDescent(fonts[0])) * scale).rounded(.up) / scale
    cell = CGSize(width: width, height: max(1 / scale, height))
  }

  // MARK: - Scrolling

  func scrollToEnd() {
    togle_terminal_scroll_to_end(engine)
  }

  var wantsWheel: Bool { togle_terminal_wants_wheel(engine) }

  func wheel(up: Bool, at point: Place) -> Data {
    var bytes = [UInt8](repeating: 0, count: 64)
    let written = bytes.withUnsafeMutableBufferPointer {
      togle_terminal_wheel(engine, up, UInt16(point.col), UInt16(point.row), $0.baseAddress, $0.count)
    }
    return Data(bytes.prefix(written))
  }

  /// Shows the rows from this one on, counted from the start of the history.
  func scroll(to row: Int) {
    togle_terminal_scroll_to(engine, UInt64(max(0, row)))
  }

  /// How tall the page is in a view of this height: the history, then the rows that are written on. While they leave
  /// room, the program's own page starts at the top of the view, as it does on a computer.
  func pageHeight(in view: CGFloat) -> CGFloat {
    CGFloat(totalRows - rows) * cell.height + max(CGFloat(usedRows) * cell.height, view)
  }

  /// Whether the program asked for a moment without drawing.
  var holds: Bool { togle_terminal_holds(engine) }

  /// Takes over what changed since the last time.
  func read() {
    let context = Unmanaged.passUnretained(self).toOpaque()
    _ = togle_terminal_read(
      engine, &frame,
      { context, row in
        guard let context, let row else { return }
        Unmanaged<TerminalScreen>.fromOpaque(context).takeUnretainedValue().take(row.pointee)
      }, context)
    let place = togle_terminal_scroll(engine)
    firstRow = Int(place.first)
    totalRows = Int(place.total)
    if firstRow + rows >= totalRows {
      let lastWritten = lines.lastIndex(where: { $0.used }) ?? -1
      usedRows = max(lastWritten, Int(frame.cursor_row)) + 1
    }
  }

  /// What the rows that show say, for someone who listens to the screen.
  var words: String {
    lines.map { line in
      var row = ""
      for item in line.cells where !has(item, TOGLE_CELL_TAIL) {
        let start = Int(item.text_start)
        let text = line.text[start..<start + Int(item.text_length)]
        row += text.isEmpty ? " " : String(decoding: text, as: UTF16.self)
      }
      while row.last == " " { row.removeLast() }
      return row
    }.joined(separator: "\n")
  }

  private func take(_ row: TogleTerminalRow) {
    let index = Int(row.index)
    guard lines.indices.contains(index) else { return }
    var line = Line()
    line.cells = Array(UnsafeBufferPointer(start: row.cells, count: Int(row.count)))
    let length = line.cells.map { Int($0.text_start) + Int($0.text_length) }.max() ?? 0
    line.text = Array(UnsafeBufferPointer(start: row.text, count: length))
    if row.selection_start >= 0, row.selection_end >= row.selection_start {
      line.selection = Int(row.selection_start)...Int(row.selection_end)
    }
    line.used = row.used
    lines[index] = line
  }

  // MARK: - Selecting

  typealias Place = (col: Int, row: Int)

  /// Where a selection starts and ends in the rows that show. The end is the cell after the last one.
  var selection: (start: Place, end: Place)? {
    guard let top = lines.firstIndex(where: { $0.selection != nil }),
      let bottom = lines.lastIndex(where: { $0.selection != nil }),
      let first = lines[top].selection, let last = lines[bottom].selection
    else { return nil }
    let cells = lines[bottom].cells
    let wide = cells.indices.contains(last.upperBound) && has(cells[last.upperBound], TOGLE_CELL_WIDE)
    return (start: (col: first.lowerBound, row: top), end: (col: last.upperBound + (wide ? 2 : 1), row: bottom))
  }

  func selectWord(at place: Place) -> Bool {
    togle_terminal_select_word(engine, UInt16(place.col), UInt16(place.row))
  }

  func select(from start: Place, to end: Place) {
    togle_terminal_select(engine, UInt16(start.col), UInt16(start.row), UInt16(end.col), UInt16(end.row))
  }

  func selectAll() -> Bool {
    togle_terminal_select_all(engine)
  }

  func clearSelection() {
    togle_terminal_clear_selection(engine)
  }

  var selectedText: String {
    String(decoding: collect { togle_terminal_selected_text(engine, $0, $1) }, as: UTF8.self)
  }

  // MARK: - Drawing

  /// Draws the terminal into a context whose origin is the top left corner. `top` is how far the first of the engine's
  /// rows lies above that corner.
  func draw(in context: CGContext, size: CGSize, top: CGFloat) {
    context.setFillColor(color(frame.background))
    context.fill(CGRect(origin: .zero, size: size))
    context.textMatrix = .identity
    for (index, line) in lines.enumerated() {
      let y = CGFloat(index) * cell.height - top
      if y + cell.height <= 0 || y >= size.height { continue }
      drawLine(line, in: context, y: y)
    }
  }

  private func drawLine(_ line: Line, in context: CGContext, y: CGFloat) {
    let cells = line.cells
    var first = 0
    while first < cells.count {
      // Neighbours of one colour are one rectangle. A wide character's second cell has the colour of its first.
      var last = first
      while last + 1 < cells.count,
        cells[last + 1].background == cells[first].background || has(cells[last + 1], TOGLE_CELL_TAIL)
      {
        last += 1
      }
      if cells[first].background != frame.background {
        let left = snap(CGFloat(first) * cell.width)
        context.setFillColor(color(cells[first].background))
        context.fill(CGRect(x: left, y: y, width: snap(CGFloat(last + 1) * cell.width) - left, height: cell.height))
      }
      first = last + 1
    }

    var run = Run()
    for (col, item) in cells.enumerated() where item.text_length > 0 {
      let start = Int(item.text_start)
      let text = line.text[start..<start + Int(item.text_length)]
      let wide = has(item, TOGLE_CELL_WIDE)
      let room = wide ? cell.width * 2 : cell.width
      let x = CGFloat(col) * cell.width
      let ink = has(item, TOGLE_CELL_FAINT) ? item.foreground & 0x00FF_FFFF | 0xA000_0000 : item.foreground
      let style = (has(item, TOGLE_CELL_BOLD) ? 1 : 0) + (has(item, TOGLE_CELL_ITALIC) ? 2 : 0)
      let code = scalar(text)

      if code < Self.firstSymbol, text.count == 1, let glyph = self.glyph(for: UniChar(code), style: style) {
        // Plain letters of one style and colour are drawn together.
        if run.style != style || run.ink != ink { flush(&run, in: context, y: y) }
        run.style = style
        run.ink = ink
        run.glyphs.append(glyph)
        run.places.append(CGPoint(x: x, y: 0))
      } else {
        flush(&run, in: context, y: y)
        context.setFillColor(color(ink))
        context.setStrokeColor(color(ink))
        let left = Int((x * scale).rounded())
        let shape = CellShapes.Cell(
          left: left, right: Int(((x + room) * scale).rounded()), top: Int((y * scale).rounded()),
          bottom: Int(((y + cell.height) * scale).rounded()), thin: max(1, Int((cell.width * scale / 8).rounded())),
          scale: scale)
        if !CellShapes.draw(code, in: context, cell: shape) {
          let next = col + 1
          let spare = next < cells.count && cells[next].text_length == 0 && !has(cells[next], TOGLE_CELL_TAIL)
          drawSymbol(
            text, code: code, style: style, ink: color(ink), in: context,
            at: CGRect(x: x, y: y, width: room, height: cell.height), spare: spare ? cell.width * Self.overhang : 0,
            wide: wide)
        }
      }
      if has(item, TOGLE_CELL_UNDERLINE) || has(item, TOGLE_CELL_STRIKETHROUGH) {
        flush(&run, in: context, y: y)
        context.setFillColor(color(ink))
        // Whole pixels, so that the pieces under neighbouring letters make one line.
        let rule = CGRect(x: snap(x), y: 0, width: snap(x + room) - snap(x), height: 1)
        if has(item, TOGLE_CELL_UNDERLINE) {
          context.fill(rule.offsetBy(dx: 0, dy: y + cell.height - rule.height))
        }
        if has(item, TOGLE_CELL_STRIKETHROUGH) {
          context.fill(rule.offsetBy(dx: 0, dy: snap(y + cell.height / 2)))
        }
      }
    }
    flush(&run, in: context, y: y)
  }

  /// Letters waiting to be drawn together.
  private struct Run {
    var style = 0
    var ink: UInt32 = 0
    var glyphs: [CGGlyph] = []
    var places: [CGPoint] = []
  }

  private func flush(_ run: inout Run, in context: CGContext, y: CGFloat) {
    guard !run.glyphs.isEmpty else { return }
    context.saveGState()
    stand(in: context, at: CGPoint(x: 0, y: y + ascent))
    context.setFillColor(color(run.ink))
    CTFontDrawGlyphs(fonts[run.style], run.glyphs, run.places, run.glyphs.count, context)
    context.restoreGState()
    run.glyphs.removeAll(keepingCapacity: true)
    run.places.removeAll(keepingCapacity: true)
  }

  /// Puts the origin on a line of text and turns y upwards, as fonts have it. Without this, letters hang upside down.
  private func stand(in context: CGContext, at origin: CGPoint) {
    context.translateBy(x: origin.x, y: origin.y)
    context.scaleBy(x: 1, y: -1)
    // A symbol leaves the text position at its end, and restoring the context does not take that back.
    context.textPosition = .zero
  }

  private func glyph(for character: UniChar, style: Int) -> CGGlyph? {
    if let known = glyphs[style][character] { return known == 0 ? nil : known }
    var letter = character
    var shape = CGGlyph()
    let found = CTFontGetGlyphsForCharacters(fonts[style], &letter, &shape, 1)
    glyphs[style][character] = found ? shape : 0
    return found ? shape : nil
  }

  /// A symbol, an accent or a character of another script. It may come from another font, often wider than a cell.
  private func drawSymbol(
    _ text: ArraySlice<UniChar>, code: UInt32, style: Int, ink: CGColor, in context: CGContext, at place: CGRect,
    spare: CGFloat, wide: Bool
  ) {
    var units = Array(text)
    // In a single cell it is a character, not a coloured picture.
    if units.count == 1, !wide { units.append(Self.textPresentation) }
    let isIcon = Self.icons.contains { $0.contains(code) }
    let font = isIcon ? symbolFont ?? fonts[0] : fonts[style]
    let string = NSAttributedString(
      string: String(decoding: units, as: UTF16.self),
      attributes: [
        NSAttributedString.Key(kCTFontAttributeName as String): font,
        NSAttributedString.Key(kCTForegroundColorAttributeName as String): ink,
      ])
    let line = CTLineCreateWithAttributedString(string)
    let width = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
    context.saveGState()
    if width <= place.width + 0.5 {
      stand(in: context, at: CGPoint(x: place.minX + max(0, (place.width - width) / 2), y: place.minY + ascent))
    } else {
      // Wider than its cell: it takes the spare room, and shrinks if that is not enough.
      let shrink = min(1, (place.width + spare) / width)
      context.translateBy(x: place.minX, y: place.midY)
      context.scaleBy(x: shrink, y: shrink)
      stand(in: context, at: CGPoint(x: 0, y: ascent - place.height / 2))
    }
    CTLineDraw(line, context)
    context.restoreGState()
  }

  enum Cursor {
    case none
    /// An outline while keys do not go here, the way a terminal shows its cursor when another window has the keyboard.
    case outline
    case full
  }

  func drawCursor(_ look: Cursor, in context: CGContext, top: CGFloat) {
    guard look != .none, frame.cursor_visible, frame.cursor_row >= 0, frame.cursor_col >= 0 else { return }
    let place = CGRect(
      x: CGFloat(frame.cursor_col) * cell.width, y: CGFloat(frame.cursor_row) * cell.height - top, width: cell.width,
      height: cell.height)
    let ink = color(frame.cursor_color)
    context.setFillColor(ink)
    if look == .outline || frame.cursor_style == Int32(TOGLE_CURSOR_OUTLINE) {
      context.setStrokeColor(ink)
      context.setLineWidth(1)
      context.stroke(place.insetBy(dx: 0.5, dy: 0.5))
    } else if frame.cursor_style == Int32(TOGLE_CURSOR_BAR) {
      context.fill(CGRect(x: place.minX, y: place.minY, width: 2, height: place.height))
    } else if frame.cursor_style == Int32(TOGLE_CURSOR_UNDERLINE) {
      context.fill(CGRect(x: place.minX, y: place.maxY - 2, width: place.width, height: 2))
    } else {
      context.saveGState()
      context.setAlpha(0.67)
      context.fill(place)
      context.restoreGState()
    }
  }

  private func has(_ cell: TogleTerminalCell, _ flag: Int) -> Bool {
    Int(cell.flags) & flag != 0
  }

  private func snap(_ value: CGFloat) -> CGFloat { (value * scale).rounded() / scale }

  private func scalar(_ text: ArraySlice<UniChar>) -> UInt32 {
    let first = text[text.startIndex]
    if UTF16.isLeadSurrogate(first), text.count > 1 {
      return 0x10000 + (UInt32(first) - 0xD800) << 10 + UInt32(text[text.startIndex + 1]) - 0xDC00
    }
    return UInt32(first)
  }

  private func color(_ argb: UInt32) -> CGColor {
    if let known = colors[argb] { return known }
    let part = { (shift: UInt32) -> CGFloat in CGFloat((argb >> shift) & 0xFF) / 255 }
    let made = CGColor(srgbRed: part(16), green: part(8), blue: part(0), alpha: part(24))
    // Programs use a few dozen colours. A picture drawn in text could use any number.
    if colors.count > 4096 { colors.removeAll() }
    colors[argb] = made
    return made
  }

  // The font for letters has the characters below this one. From here on they may come from another font.
  private static let firstSymbol: UInt32 = 0x2010
  private static let textPresentation: UniChar = 0xFE0E
  private static let overhang: CGFloat = 0.4
  /// Where the Nerd Fonts keep their icons: Unicode's private-use areas.
  private static let icons: [ClosedRange<UInt32>] = [0xE000...0xF8FF, 0xF0000...0x10FFFF]
}
