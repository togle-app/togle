import UIKit

/// The terminal on the phone: touch, the keyboard and scrolling. TerminalScreen knows what it looks like.
///
/// It scrolls like any list on an iPhone: its height is the history and the grid together, and only the rows that show
/// are drawn. Opening the keyboard makes it shorter and leaves the grid as it is, so the program need not draw anew.
final class TerminalView: UIScrollView, UIScrollViewDelegate, UIKeyInput {
  var onInput: ((Data) -> Void)?
  var onGrid: ((_ cols: Int, _ rows: Int) -> Void)?
  var onTextSize: ((_ step: Int) -> Void)?
  var onModifiersUsed: (() -> Void)?
  var onUnsafePaste: (() -> Void)?

  /// The grid the app asks for. No rows means as many as fit.
  var wantedCols = 80
  var wantedRows: Int?

  /// Ctrl and Alt held in the app's row of keys. The next key uses them up.
  var modifiers: UInt32 = 0

  /// Whether keys go to the terminal. While it is off, the view only shows and no keyboard opens.
  var typing = false {
    didSet {
      guard typing != oldValue else { return }
      if !typing {
        resignFirstResponder()
      } else if window != nil {
        becomeFirstResponder()
      }
      syncBlink()
      canvas.setNeedsDisplay()
    }
  }

  private let terminal: TerminalScreen
  private let canvas = Canvas()
  private let toEnd = UIButton(type: .system)

  private var fittedWidth: CGFloat = 0
  private var tallest: CGFloat = 0
  private var following = true
  private var holdSince: CFTimeInterval?

  private var selecting = false
  private var anchor: TerminalScreen.Place = (0, 0)
  private var lastPlace: TerminalScreen.Place = (0, 0)
  private var grip: Grip?
  private let editMenu = UIEditMenuInteraction(delegate: nil)
  private lazy var gripPan = UIPanGestureRecognizer(target: self, action: #selector(gripMoved))

  /// Copied text that may run as commands. It waits for the person's yes.
  private var unsafePaste: String?

  private var blink: Timer?
  private var cursorOn = true

  init(terminal: TerminalScreen) {
    self.terminal = terminal
    super.init(frame: .zero)
    delegate = self
    contentInsetAdjustmentBehavior = .never
    alwaysBounceVertical = true
    indicatorStyle = .white
    canvas.paint = { [weak self] context, size in self?.paint(in: context, size: size) }
    canvas.words = { [weak self] in self?.terminal.words }
    addSubview(canvas)

    toEnd.setImage(UIImage(systemName: "chevron.down"), for: .normal)
    toEnd.accessibilityLabel = "Go to the end"
    toEnd.tintColor = UIColor(red: 0.91, green: 0.93, blue: 0.96, alpha: 1)
    toEnd.backgroundColor = UIColor(red: 0.12, green: 0.14, blue: 0.19, alpha: 0.9)
    toEnd.layer.cornerRadius = 20
    toEnd.bounds = CGRect(x: 0, y: 0, width: 40, height: 40)
    toEnd.isHidden = true
    toEnd.addTarget(self, action: #selector(goToEnd), for: .touchUpInside)
    addSubview(toEnd)

    addInteraction(editMenu)
    addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped)))
    addGestureRecognizer(UILongPressGestureRecognizer(target: self, action: #selector(pressed)))
    addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(pinched)))
    addGestureRecognizer(gripPan)
    // A finger on a selection's handle moves the handle, not the page.
    panGestureRecognizer.require(toFail: gripPan)
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) {
    fatalError("A terminal is made in code.")
  }

  func setColors(foreground: String?, background: String?, cursor: String?, selection: String?) {
    terminal.setColors(foreground: foreground, background: background, cursor: cursor, selection: selection)
    setNeedsLayout()
  }

  // MARK: - Output

  /// What a program printed. Many pieces in one moment are drawn once.
  func write(_ text: String) {
    terminal.write(text)
    cursorOn = true
    setNeedsLayout()
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    guard bounds.width > 0, bounds.height > 0 else { return }
    fitGrid()
    refresh()
  }

  private func fitGrid() {
    tallest = bounds.width == fittedWidth ? max(tallest, bounds.height) : bounds.height
    fittedWidth = bounds.width
    let scale = traitCollection.displayScale > 0 ? traitCollection.displayScale : 3
    let changed = terminal.fit(
      width: bounds.width, height: tallest, cols: wantedCols, rows: wantedRows, scale: scale)
    if changed {
      if selecting { clearSelection() }
      onGrid?(terminal.cols, terminal.rows)
    }
  }

  /// Brings the engine, the scroll position and the picture together.
  private func refresh() {
    if waitsForProgram() { return }
    let height = terminal.cell.height
    if following {
      terminal.scrollToEnd()
    } else {
      terminal.scroll(to: Int(max(0, bounds.minY) / height))
    }
    terminal.read()

    // The page ends with the last row that is written on. The empty ones below it are nothing to scroll to.
    let written = terminal.totalRows - terminal.rows + terminal.usedRows
    let size = CGSize(width: bounds.width, height: CGFloat(written) * height)
    if contentSize != size { contentSize = size }
    if following, !isTouched, abs(contentOffset.y - endOffset) >= 0.5 {
      contentOffset = CGPoint(x: 0, y: endOffset)
    }
    canvas.frame = bounds
    canvas.setNeedsDisplay()
    toEnd.isHidden = following || contentOffset.y >= endOffset - 1
    toEnd.center = CGPoint(x: bounds.maxX - 32, y: bounds.maxY - 32)
    syncBlink()
  }

  /// A program may ask for a moment without drawing, to change several things at once. It gets half a second at most.
  private func waitsForProgram() -> Bool {
    guard terminal.holds else {
      holdSince = nil
      return false
    }
    let now = CACurrentMediaTime()
    let since = holdSince ?? now
    holdSince = since
    if now - since > 0.5 { return false }
    perform(#selector(UIView.setNeedsLayout), with: nil, afterDelay: 0.05)
    return true
  }

  // MARK: - Scrolling

  /// How far to scroll so that the end of what is written shows, and the cursor with it.
  private var endOffset: CGFloat { max(0, contentSize.height - bounds.height) }

  /// While a finger or its swing moves the page, the page is the person's.
  private var isTouched: Bool { isTracking || isDragging || isDecelerating }

  func scrollViewDidScroll(_ scrollView: UIScrollView) {
    if isTouched { following = contentOffset.y >= endOffset - terminal.cell.height / 2 }
  }

  func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate decelerate: Bool) {
    if !decelerate { setNeedsLayout() }
  }

  func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) {
    setNeedsLayout()
  }

  @objc private func goToEnd() {
    following = true
    setNeedsLayout()
  }

  // MARK: - Drawing

  /// Draws what shows. It stays in place while the page moves under it.
  private final class Canvas: UIView {
    var paint: ((CGContext, CGSize) -> Void)?
    var words: (() -> String?)?

    override init(frame: CGRect) {
      super.init(frame: frame)
      isOpaque = true
      isUserInteractionEnabled = false
      contentMode = .redraw
      isAccessibilityElement = true
      accessibilityIdentifier = "terminal"
      accessibilityLabel = "Terminal"
      accessibilityTraits = .staticText
    }

    /// VoiceOver reads what shows.
    override var accessibilityValue: String? {
      get { words?() }
      set {}
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
      fatalError("A canvas is made in code.")
    }

    override func draw(_ rect: CGRect) {
      guard let context = UIGraphicsGetCurrentContext() else { return }
      paint?(context, bounds.size)
    }
  }

  /// How far the engine's first row lies above the view.
  private var rowsTop: CGFloat {
    bounds.minY - CGFloat(terminal.firstRow) * terminal.cell.height
  }

  private func paint(in context: CGContext, size: CGSize) {
    terminal.draw(in: context, size: size, top: rowsTop)
    let cursor: TerminalScreen.Cursor = !typing ? .outline : cursorOn ? .full : .none
    terminal.drawCursor(cursor, in: context, top: rowsTop)
    guard let points = gripPoints else { return }
    context.setFillColor(UIColor(red: 0.6, green: 0.65, blue: 1, alpha: 1).cgColor)
    for point in [points.start, points.end] {
      let stem = terminal.cell.height / 3
      context.fill(CGRect(x: point.x - 1, y: point.y - stem, width: 2, height: stem + 8))
      context.fillEllipse(in: CGRect(x: point.x - 8, y: point.y, width: 16, height: 16))
    }
  }

  private func syncBlink() {
    let wants =
      typing && window != nil && terminal.frame.cursor_blinks && terminal.frame.cursor_visible
      && !UIAccessibility.isReduceMotionEnabled
    if !wants {
      blink?.invalidate()
      blink = nil
      cursorOn = true
    } else if blink == nil {
      // The timer keeps this view alive, and ends when the view leaves the screen.
      blink = Timer.scheduledTimer(
        timeInterval: 0.6, target: self, selector: #selector(turnCursor), userInfo: nil, repeats: true)
    }
  }

  @objc private func turnCursor() {
    cursorOn.toggle()
    canvas.setNeedsDisplay()
  }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    if typing, window != nil { becomeFirstResponder() }
    syncBlink()
  }

  // MARK: - Selecting

  private enum Grip {
    case start
    case end
  }

  /// Where the two handles hang, in the canvas.
  private var gripPoints: (start: CGPoint, end: CGPoint)? {
    guard selecting, let selection = terminal.selection else { return nil }
    let point = { (place: TerminalScreen.Place) -> CGPoint in
      CGPoint(
        x: CGFloat(place.col) * self.terminal.cell.width,
        y: CGFloat(place.row + 1) * self.terminal.cell.height - self.rowsTop)
    }
    return (start: point(selection.start), end: point(selection.end))
  }

  private func place(at point: CGPoint) -> TerminalScreen.Place {
    let col = Int(max(0, point.x) / terminal.cell.width)
    let row = Int(max(0, point.y + rowsTop) / terminal.cell.height)
    return (col: min(col, terminal.cols - 1), row: min(row, terminal.rows - 1))
  }

  @objc private func pressed(_ press: UILongPressGestureRecognizer) {
    guard terminal.cols > 0 else { return }
    let here = place(at: press.location(in: canvas))
    switch press.state {
    case .began:
      UIImpactFeedbackGenerator(style: .medium).impactOccurred()
      anchor = here
      lastPlace = here
      selecting = terminal.selectWord(at: here)
      setNeedsLayout()
    case .changed:
      // Keep dragging without lifting: the selection grows from the pressed cell.
      guard selecting, here != lastPlace else { return }
      lastPlace = here
      terminal.select(from: anchor, to: here)
      setNeedsLayout()
    case .ended:
      showMenu(at: press.location(in: self))
    default:
      break
    }
  }

  override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
    guard recognizer === gripPan else { return super.gestureRecognizerShouldBegin(recognizer) }
    guard let points = gripPoints else { return false }
    let touch = recognizer.location(in: canvas)
    let far = { (point: CGPoint) -> CGFloat in hypot(touch.x - point.x, touch.y - point.y - 8) }
    let (toStart, toEnd) = (far(points.start), far(points.end))
    grip = min(toStart, toEnd) > 30 ? nil : toEnd <= toStart ? .end : .start
    return grip != nil
  }

  @objc private func gripMoved(_ pan: UIPanGestureRecognizer) {
    switch pan.state {
    case .began:
      guard let selection = terminal.selection else { return }
      anchor = grip == .end ? selection.start : (col: max(0, selection.end.col - 1), row: selection.end.row)
      editMenu.dismissMenu()
    case .changed:
      // The handle hangs under its row, so the finger is one row lower than what it points at.
      var touch = pan.location(in: canvas)
      touch.y -= terminal.cell.height
      terminal.select(from: anchor, to: place(at: touch))
      setNeedsLayout()
    case .ended:
      showMenu(at: pan.location(in: self))
    default:
      break
    }
  }

  private func clearSelection() {
    selecting = false
    terminal.clearSelection()
    editMenu.dismissMenu()
    setNeedsLayout()
  }

  private func showMenu(at point: CGPoint) {
    editMenu.presentEditMenu(with: UIEditMenuConfiguration(identifier: nil, sourcePoint: point))
  }

  // iOS makes the menu of these and names them. On a connected keyboard they are Cmd+C, Cmd+V and Cmd+A.
  override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
    switch action {
    case #selector(copy(_:)): return selecting
    case #selector(paste(_:)): return typing && UIPasteboard.general.hasStrings
    case #selector(selectAll(_:)): return true
    default: return false
    }
  }

  override func copy(_ sender: Any?) {
    UIPasteboard.general.string = terminal.selectedText
    clearSelection()
  }

  override func paste(_ sender: Any?) {
    pasteText(confirmed: false)
  }

  override func selectAll(_ sender: Any?) {
    selecting = terminal.selectAll()
    setNeedsLayout()
    showMenu(at: CGPoint(x: bounds.midX, y: bounds.midY))
  }

  // MARK: - Touch and keys

  @objc private func tapped() {
    if selecting {
      clearSelection()
    } else if typing {
      becomeFirstResponder()
    }
  }

  /// A pinch asks the app for larger or smaller text, one step at a time. The app answers with another grid.
  @objc private func pinched(_ pinch: UIPinchGestureRecognizer) {
    guard pinch.state == .changed, pinch.scale >= 1.2 || pinch.scale <= 1 / 1.2 else { return }
    onTextSize?(pinch.scale > 1 ? 1 : -1)
    pinch.scale = 1
  }

  override var canBecomeFirstResponder: Bool { typing }

  var hasText: Bool { true }

  func insertText(_ text: String) {
    if text == "\n" {
      press("enter", held: 0)
    } else {
      enter(text)
    }
  }

  func deleteBackward() {
    press("backspace", held: 0)
  }

  // A terminal wants each key as it is pressed, with nothing corrected.
  var autocapitalizationType: UITextAutocapitalizationType = .none
  var autocorrectionType: UITextAutocorrectionType = .no
  var spellCheckingType: UITextSpellCheckingType = .no
  var smartQuotesType: UITextSmartQuotesType = .no
  var smartDashesType: UITextSmartDashesType = .no
  var smartInsertDeleteType: UITextSmartInsertDeleteType = .no
  var keyboardAppearance: UIKeyboardAppearance = .dark

  /// Keys of a keyboard that is connected to the phone. Its letters come through insertText.
  override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
    var others = presses
    for item in presses {
      guard typing, let key = item.key, let name = Self.name(of: key) else { continue }
      others.remove(item)
      var held: UInt32 = 0
      if key.modifierFlags.contains(.shift) { held |= UInt32(TOGLE_HELD_SHIFT) }
      if key.modifierFlags.contains(.control) { held |= UInt32(TOGLE_HELD_CTRL) }
      if key.modifierFlags.contains(.alternate) { held |= UInt32(TOGLE_HELD_ALT) }
      press(name, held: held)
    }
    if !others.isEmpty { super.pressesBegan(others, with: event) }
  }

  private static func name(of key: UIKey) -> String? {
    switch key.keyCode {
    case .keyboardEscape: return "escape"
    case .keyboardTab: return "tab"
    case .keyboardUpArrow: return "up"
    case .keyboardDownArrow: return "down"
    case .keyboardLeftArrow: return "left"
    case .keyboardRightArrow: return "right"
    case .keyboardHome: return "home"
    case .keyboardEnd: return "end"
    case .keyboardPageUp: return "pageUp"
    case .keyboardPageDown: return "pageDown"
    case .keyboardDeleteForward: return "delete"
    default:
      let chord = key.modifierFlags.contains(.control) || key.modifierFlags.contains(.alternate)
      let letter = key.charactersIgnoringModifiers
      return chord && letter.utf8.count == 1 ? letter.lowercased() : nil
    }
  }

  /// Text from the keyboard or from the app's row of keys. With Ctrl or Alt held, one character is a key press.
  func enter(_ text: String) {
    guard typing, !text.isEmpty else { return }
    if modifiers != 0, text.utf8.count == 1 {
      let bytes = terminal.key(text, held: takeModifiers())
      if !bytes.isEmpty {
        send(bytes)
        return
      }
    }
    send(Data(text.utf8))
  }

  /// A key without a character of its own, or a chord such as Ctrl+C.
  func press(_ key: String, held: UInt32) {
    guard typing else { return }
    send(terminal.key(key, held: held | takeModifiers()))
  }

  /// Pastes what was copied. When it may run as commands, the app asks the person and calls again with a yes.
  func pasteText(confirmed: Bool) {
    guard typing else { return }
    let copied = confirmed ? unsafePaste : UIPasteboard.general.string
    unsafePaste = nil
    guard let copied, !copied.isEmpty else { return }
    if confirmed || terminal.isSafeToPaste(copied) {
      send(terminal.paste(copied))
    } else {
      unsafePaste = copied
      onUnsafePaste?()
    }
  }

  private func takeModifiers() -> UInt32 {
    let held = modifiers
    if held != 0 {
      modifiers = 0
      onModifiersUsed?()
    }
    return held
  }

  private func send(_ bytes: Data) {
    guard typing, !bytes.isEmpty else { return }
    if selecting { clearSelection() }
    following = true
    cursorOn = true
    setNeedsLayout()
    onInput?(bytes)
  }
}
