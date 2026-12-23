import XCTest

/// Uses the recorded terminals in the installed app, as a person would: with taps, pinches and the phone's keyboard. It
/// checks what the terminal says and keeps a picture of each step.
@MainActor
final class TerminalCheck: XCTestCase {
  private lazy var app = XCUIApplication(bundleIdentifier: "app.togle.mobile.dev")
  private var pictures = 0

  func testRecordedTerminals() {
    app.launch()
    guard app.buttons["Terminal"].waitForExistence(timeout: 90) else { return XCTFail("There is no way in.") }
    picture("start")
    app.buttons["Terminal"].tap()

    // An agent works, asks, and goes on after a yes.
    says("I'll read the page")
    picture("working")
    XCTAssertTrue(app.buttons["Approve once"].waitForExistence(timeout: 40), "the question")
    says("Do you want to proceed?")
    hasColumns(52)
    picture("asks")
    terminal.swipeDown()
    XCTAssertTrue(app.buttons["Go to the end"].waitForExistence(timeout: 5), "the way back")
    XCTAssertFalse(words.contains("tab to amend"), "the history shows")
    picture("scrolled back")
    app.buttons["Go to the end"].tap()
    says("tab to amend")
    app.buttons["Approve once"].tap()
    says("accept edits on")
    picture("allowed")

    // Two fingers change the size of the text, one step at a time.
    terminal.pinch(withScale: 1.6, velocity: 2)
    hasColumns(40)
    picture("larger text")
    terminal.pinch(withScale: 0.5, velocity: -2)
    hasColumns(52)
    terminal.pinch(withScale: 0.5, velocity: -2)
    hasColumns(64)
    picture("smaller text")

    // Keys reach the agent's own text box.
    XCTAssertFalse(app.buttons["Type in the terminal"].exists)
    XCTAssertFalse(app.keyboards.firstMatch.exists)
    terminal.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.87)).tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10), "the keyboard")
    // A new phone explains its keyboard first.
    if app.buttons["Continue"].waitForExistence(timeout: 3) { app.buttons["Continue"].tap() }
    type("zz")
    says("zz")
    picture("typing to the agent")
    app.buttons["Stop typing"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5), "the keyboard goes away")

    // A long press takes a word.
    item("test").tap()
    says("duration_ms")
    for row in [0.3, 0.34, 0.38, 0.42] {
      terminal.coordinate(withNormalizedOffset: CGVector(dx: 0.2, dy: row)).press(forDuration: 1)
      if item("Copy").waitForExistence(timeout: 3) { break }
    }
    picture("selected")
    item("Copy").tap()

    // A new terminal starts with the keyboard up and shows each key.
    app.buttons["New terminal"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10), "the keyboard of a new terminal")
    type("ls")
    says("$ ls")
    type("\n")
    says("Nothing runs here")
    press("Up")
    says("^[[A")
    press("Control C")
    says("^C")
    press("Control")
    type("a")
    says("^A")
    press("Control C")
    sleep(1)
    XCTAssertEqual(lastLine, "website $")
    picture("new terminal")
    press("Paste")
    sleep(1)
    XCTAssertNotEqual(lastLine, "website $", "the copied word is pasted")
    picture("pasted a word")

    // A handle takes less of a selection. The end's knob hangs under the last letter, and goes to the first row's.
    selectAll()
    picture("selected all")
    let letter = terminal.frame.width / 52
    let row = letter * 1.93
    let corner = terminal.coordinate(withNormalizedOffset: .zero)
    let rows = words.split(separator: "\n").count
    corner.withOffset(CGVector(dx: CGFloat(lastLine.count) * letter, dy: CGFloat(rows) * row + 4))
      .press(forDuration: 0.1, thenDragTo: corner.withOffset(CGVector(dx: 7 * letter, dy: row + 4)))
    picture("selected less")
    item("Copy").tap()
    let before = lastLine
    press("Paste")
    says(before + "website")

    // Several lines go in only after a yes, and typing goes on after the question.
    selectAll()
    item("Copy").tap()
    press("Paste")
    let question = app.alerts["Paste several lines?"]
    XCTAssertTrue(question.waitForExistence(timeout: 5), "the question about several lines")
    picture("asks about several lines")
    question.buttons["Cancel"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "the keyboard after a no")
    XCTAssertFalse(words.contains("^M"), "nothing is pasted after a no")
    press("Paste")
    question.buttons["Paste"].tap()
    says("^M")
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "the keyboard after a yes")
    picture("pasted several lines")

    // iOS asks before an app reads what another app copied.
    press("Control C")
    UIPasteboard.general.string = "echo from another app"
    press("Paste")
    let allow = XCUIApplication(bundleIdentifier: "com.apple.springboard").buttons["Allow Paste"]
    if allow.waitForExistence(timeout: 10) {
      picture("iOS asks")
      allow.tap()
    }
    says("echo from another app")
    picture("pasted from another app")

    // It is all still there after a look at something else.
    XCUIDevice.shared.press(.home)
    sleep(2)
    app.activate()
    says("echo from another app")
    picture("back again")
    if app.buttons["Stop typing"].exists { app.buttons["Stop typing"].tap() }
    sleep(1)
    picture("watching")
    app.buttons["Close the terminal"].tap()
    XCTAssertTrue(app.buttons["Terminal"].waitForExistence(timeout: 10), "back where it began")
    XCTAssertEqual(app.state, .runningForeground)
  }

  /// How it looked when the check ended, which tells most when it failed.
  override func tearDown() {
    picture("end")
  }

  private var terminal: XCUIElement { app.descendants(matching: .any)["terminal"].firstMatch }

  /// What the terminal says to someone who listens to the screen.
  private var words: String { terminal.exists ? terminal.value as? String ?? "" : "" }

  private var lastLine: String { words.split(separator: "\n").last.map(String.init) ?? "" }

  /// Waits until the terminal has this many columns. An agent draws lines as wide as its terminal.
  private func hasColumns(_ count: Int, line: UInt = #line) {
    let end = Date(timeIntervalSinceNow: 10)
    var widest = 0
    repeat {
      widest = words.split(separator: "\n").map(\.count).max() ?? 0
      if widest == count { return }
      usleep(300_000)
    } while Date() < end
    XCTAssertEqual(widest, count, "columns", line: line)
  }

  /// Waits until the terminal says this.
  private func says(_ text: String, within seconds: TimeInterval = 20, line: UInt = #line) {
    let end = Date(timeIntervalSinceNow: seconds)
    while !words.contains(text) {
      if Date() > end { return XCTFail("The terminal does not say “\(text)”. It says:\n\(words)", line: line) }
      usleep(300_000)
    }
  }

  private func selectAll() {
    terminal.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.1)).press(forDuration: 1)
    item("Select All").tap()
    XCTAssertTrue(item("Copy").waitForExistence(timeout: 5), "the menu of a selection")
  }

  /// Presses keys of the phone's keyboard, one by one.
  private func type(_ keys: String) {
    for key in keys {
      if key == "\n" {
        app.keyboards.buttons.matching(NSPredicate(format: "label ==[c] 'return'")).firstMatch.tap()
      } else {
        app.keyboards.keys[String(key)].tap()
      }
    }
  }

  /// Presses a key in the row over the keyboard. The row is wider than the phone, so it may have to move first.
  private func press(_ name: String) {
    let key = app.buttons[name]
    let corner = app.windows.firstMatch.coordinate(withNormalizedOffset: .zero)
    for _ in 0..<4 where !key.isHittable {
      let place = key.frame
      let (from, to): (CGFloat, CGFloat) = place.midX > app.frame.midX ? (260, 60) : (60, 260)
      corner.withOffset(CGVector(dx: from, dy: place.midY))
        .press(forDuration: 0.05, thenDragTo: corner.withOffset(CGVector(dx: to, dy: place.midY)))
      sleep(1)
    }
    key.tap()
  }

  /// A tab of the pill or an item of a menu, whatever type XCTest sees in it.
  private func item(_ label: String) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", label)).firstMatch
  }

  private func picture(_ name: String) {
    pictures += 1
    let shot = XCUIScreen.main.screenshot()
    let kept = XCTAttachment(screenshot: shot)
    kept.name = name
    kept.lifetime = .keepAlways
    add(kept)
    if let folder = ProcessInfo.processInfo.environment["PICTURES"] {
      let file = URL(fileURLWithPath: folder).appendingPathComponent(String(format: "%02d %@.png", pictures, name))
      try? shot.pngRepresentation.write(to: file)
    }
  }
}
