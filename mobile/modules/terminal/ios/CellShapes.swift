import CoreGraphics

/// Characters drawn as shapes, the way CellShapes.kt draws them on Android. Box lines and blocks reach the edges of
/// their cells: a font draws them at a size of its own, which leaves gaps between the rows. The player symbols that
/// coding agents print would come as coloured pictures.
enum CellShapes {
  /// A cell in whole pixels, so that the edges of two neighbours meet.
  struct Cell {
    let left: Int
    let right: Int
    let top: Int
    let bottom: Int
    /// How thick a thin line is. Every cell has the same, so a long line keeps one thickness.
    let thin: Int
    let scale: CGFloat

    var middle: Int { (left + right) / 2 }
    var centre: Int { (top + bottom) / 2 }
    var width: Int { right - left }
    var height: Int { bottom - top }
  }

  /// Draws the character in the context's fill and stroke colour. False means that the font should draw it.
  static func draw(_ code: UInt32, in context: CGContext, cell: Cell) -> Bool {
    switch code {
    case 0x23BF: corner(context, cell)
    case 0x23F4...0x23FA: player(code, context, cell)
    case 0x2580...0x259F: block(code, context, cell)
    case 0x256D...0x2570: arc(code, context, cell)
    case 0x2500...0x257F: return lines(code, context, cell)
    default: return false
    }
    return true
  }

  private static func fill(
    _ context: CGContext, _ cell: Cell, left: Int, top: Int, right: Int, bottom: Int
  ) {
    let scale = cell.scale
    context.fill(
      CGRect(
        x: CGFloat(left) / scale, y: CGFloat(top) / scale,
        width: CGFloat(right - left) / scale, height: CGFloat(bottom - top) / scale))
  }

  /// U+23BF, the corner that ties a result to the step above it.
  private static func corner(_ context: CGContext, _ cell: Cell) {
    let left = cell.middle - cell.thin / 2
    let foot = cell.top + cell.height * 5 / 8
    fill(context, cell, left: left, top: cell.top, right: left + cell.thin, bottom: foot)
    fill(context, cell, left: left, top: foot - cell.thin, right: cell.right, bottom: foot)
  }

  /// Play, pause, stop and record. They are as wide as a letter and stand in the middle of the row.
  private static func player(_ code: UInt32, _ context: CGContext, _ cell: Cell) {
    let half = CGFloat(cell.width) * 0.42 / cell.scale
    let x = CGFloat(cell.left + cell.right) / 2 / cell.scale
    let y = CGFloat(cell.top + cell.bottom) / 2 / cell.scale
    context.beginPath()
    switch code {
    case 0x23F4, 0x23F5:
      let tip = code == 0x23F5 ? half : -half
      context.move(to: CGPoint(x: x - tip, y: y - half * 1.15))
      context.addLine(to: CGPoint(x: x + tip, y: y))
      context.addLine(to: CGPoint(x: x - tip, y: y + half * 1.15))
    case 0x23F6, 0x23F7:
      let tip = code == 0x23F7 ? half : -half
      context.move(to: CGPoint(x: x - half * 1.15, y: y - tip))
      context.addLine(to: CGPoint(x: x, y: y + tip))
      context.addLine(to: CGPoint(x: x + half * 1.15, y: y - tip))
    case 0x23F8:
      context.addRect(CGRect(x: x - half, y: y - half * 1.1, width: half * 0.75, height: half * 2.2))
      context.addRect(CGRect(x: x + half * 0.25, y: y - half * 1.1, width: half * 0.75, height: half * 2.2))
    case 0x23F9:
      context.addRect(CGRect(x: x - half, y: y - half, width: half * 2, height: half * 2))
    default:
      context.addEllipse(in: CGRect(x: x - half, y: y - half, width: half * 2, height: half * 2))
    }
    context.closePath()
    context.fillPath()
  }

  private static func lines(_ code: UInt32, _ context: CGContext, _ cell: Cell) -> Bool {
    if let dash = dashes[code] {
      let thick = cell.thin * dash.weight
      let length = dash.upright ? cell.height : cell.width
      for part in 0..<dash.parts {
        let from = length * part / dash.parts + length / dash.parts / 5
        let to = length * (part + 1) / dash.parts - length / dash.parts / 5
        if dash.upright {
          let left = cell.middle - thick / 2
          fill(context, cell, left: left, top: cell.top + from, right: left + thick, bottom: cell.top + to)
        } else {
          let top = cell.centre - thick / 2
          fill(context, cell, left: cell.left + from, top: top, right: cell.left + to, bottom: top + thick)
        }
      }
      return true
    }
    guard let arms = arms(of: code) else { return false }
    let (toLeft, toTop, toRight, toBottom) =
      (arms[0] * cell.thin, arms[1] * cell.thin, arms[2] * cell.thin, arms[3] * cell.thin)
    // An arm reaches across the line it meets, so a corner is closed.
    let across = max(toTop, toBottom)
    let along = max(toLeft, toRight)
    let joinLeft = cell.middle - across / 2
    let joinTop = cell.centre - along / 2
    if toLeft > 0 {
      let top = cell.centre - toLeft / 2
      fill(context, cell, left: cell.left, top: top, right: joinLeft + across, bottom: top + toLeft)
    }
    if toRight > 0 {
      let top = cell.centre - toRight / 2
      fill(context, cell, left: joinLeft, top: top, right: cell.right, bottom: top + toRight)
    }
    if toTop > 0 {
      let left = cell.middle - toTop / 2
      fill(context, cell, left: left, top: cell.top, right: left + toTop, bottom: joinTop + along)
    }
    if toBottom > 0 {
      let left = cell.middle - toBottom / 2
      fill(context, cell, left: left, top: joinTop, right: left + toBottom, bottom: cell.bottom)
    }
    return true
  }

  private static func arc(_ code: UInt32, _ context: CGContext, _ cell: Cell) {
    let scale = cell.scale
    // The middle of the straight lines this one continues.
    let x = (CGFloat(cell.middle - cell.thin / 2) + CGFloat(cell.thin) / 2) / scale
    let y = (CGFloat(cell.centre - cell.thin / 2) + CGFloat(cell.thin) / 2) / scale
    let toRight = code == 0x256D || code == 0x2570
    let down = code == 0x256D || code == 0x256E
    let endX = CGFloat(toRight ? cell.right : cell.left) / scale
    let endY = CGFloat(down ? cell.bottom : cell.top) / scale
    let radius = min(abs(endX - x), abs(endY - y))
    context.beginPath()
    context.move(to: CGPoint(x: endX, y: y))
    context.addLine(to: CGPoint(x: toRight ? x + radius : x - radius, y: y))
    context.addQuadCurve(to: CGPoint(x: x, y: down ? y + radius : y - radius), control: CGPoint(x: x, y: y))
    context.addLine(to: CGPoint(x: x, y: endY))
    context.setLineWidth(CGFloat(cell.thin) / scale)
    context.strokePath()
  }

  private static func block(_ code: UInt32, _ context: CGContext, _ cell: Cell) {
    let middle = cell.left + (cell.width + 1) / 2
    let centre = cell.top + (cell.height + 1) / 2
    let part = { (length: Int, eighths: Int) in Int((CGFloat(length * eighths) / 8).rounded()) }
    switch code {
    case 0x2580:
      fill(context, cell, left: cell.left, top: cell.top, right: cell.right, bottom: centre)
    case 0x2581...0x2588:
      let top = cell.bottom - part(cell.height, Int(code) - 0x2580)
      fill(context, cell, left: cell.left, top: top, right: cell.right, bottom: cell.bottom)
    case 0x2589...0x258F:
      let right = cell.left + part(cell.width, 0x2590 - Int(code))
      fill(context, cell, left: cell.left, top: cell.top, right: right, bottom: cell.bottom)
    case 0x2590:
      fill(context, cell, left: middle, top: cell.top, right: cell.right, bottom: cell.bottom)
    case 0x2591...0x2593:
      context.saveGState()
      context.setAlpha(CGFloat(code - 0x2590) / 4)
      fill(context, cell, left: cell.left, top: cell.top, right: cell.right, bottom: cell.bottom)
      context.restoreGState()
    case 0x2594:
      fill(
        context, cell, left: cell.left, top: cell.top, right: cell.right,
        bottom: cell.top + max(1, cell.height / 8))
    case 0x2595:
      fill(
        context, cell, left: cell.right - max(1, cell.width / 8), top: cell.top, right: cell.right,
        bottom: cell.bottom)
    default:
      let quarters = self.quarters[Int(code) - 0x2596]
      if quarters & 1 != 0 { fill(context, cell, left: cell.left, top: cell.top, right: middle, bottom: centre) }
      if quarters & 2 != 0 { fill(context, cell, left: middle, top: cell.top, right: cell.right, bottom: centre) }
      if quarters & 4 != 0 { fill(context, cell, left: cell.left, top: centre, right: middle, bottom: cell.bottom) }
      if quarters & 8 != 0 { fill(context, cell, left: middle, top: centre, right: cell.right, bottom: cell.bottom) }
    }
  }

  private struct Dash {
    let parts: Int
    let weight: Int
    let upright: Bool
  }

  private static let dashes: [UInt32: Dash] = [
    0x2504: Dash(parts: 3, weight: 1, upright: false), 0x2505: Dash(parts: 3, weight: 2, upright: false),
    0x2506: Dash(parts: 3, weight: 1, upright: true), 0x2507: Dash(parts: 3, weight: 2, upright: true),
    0x2508: Dash(parts: 4, weight: 1, upright: false), 0x2509: Dash(parts: 4, weight: 2, upright: false),
    0x250A: Dash(parts: 4, weight: 1, upright: true), 0x250B: Dash(parts: 4, weight: 2, upright: true),
    0x254C: Dash(parts: 2, weight: 1, upright: false), 0x254D: Dash(parts: 2, weight: 2, upright: false),
    0x254E: Dash(parts: 2, weight: 1, upright: true), 0x254F: Dash(parts: 2, weight: 2, upright: true),
  ]

  /// Each character's four arms, left, up, right and down: 0 for none, 1 for a thin line, 2 for a thick one.
  private static let straight = digits("1010202001010202")
  private static let corners = digits(
    "0011002100120022" + "1001200110022002" + "0110012002100220" + "1100210012002200"
      + "0111012102110112" + "0212022101220222" + "1101210112011102" + "1202220121022202"
      + "1011201110212021" + "1012201210222022" + "1110211011202120" + "1210221012202220"
      + "1111211111212121" + "1211111212122211" + "1221211211222221" + "2122221212222222")
  private static let halves = digits("1000010000100001" + "2000020000200002" + "1020010220100201")

  private static func digits(_ text: String) -> [Int] { text.utf8.map { Int($0) - 48 } }

  private static func arms(of code: UInt32) -> [Int]? {
    switch code {
    case 0x2500...0x2503: return four(straight, at: Int(code) - 0x2500)
    case 0x250C...0x254B: return four(corners, at: Int(code) - 0x250C)
    case 0x2574...0x257F: return four(halves, at: Int(code) - 0x2574)
    default: return nil
    }
  }

  private static func four(_ table: [Int], at index: Int) -> [Int] {
    Array(table[index * 4..<index * 4 + 4])
  }

  /// U+2596 to U+259F: the quarters each one fills. 1 is upper left, 2 upper right, 4 lower left, 8 lower right.
  private static let quarters = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14]
}
