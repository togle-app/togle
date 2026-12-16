import XCTest

/// Uses the recorded terminals in the installed app, as a person would, and keeps a picture of each step.
@MainActor
final class TerminalCheck: XCTestCase {
  private lazy var app = XCUIApplication(bundleIdentifier: "app.togle.mobile")

  func testRecordedTerminals() throws {
    continueAfterFailure = false
    app.launch()
    XCTAssertTrue(app.buttons["Terminal"].waitForExistence(timeout: 90), "the way in")
    picture("01 start")
    app.buttons["Terminal"].tap()
    sleep(4)
    picture("02 working")

    XCTAssertTrue(app.buttons["Allow once"].waitForExistence(timeout: 40), "the question")
    sleep(1)
    picture("03 asks")
    screen.swipeDown()
    sleep(2)
    picture("04 scrolled back")
    app.buttons["Go to the end"].tap()
    sleep(1)
    picture("05 at the end")
    XCUIDevice.shared.orientation = .landscapeLeft
    sleep(3)
    picture("06 sideways")
    XCUIDevice.shared.orientation = .portrait
    sleep(3)
    app.buttons["Allow once"].tap()
    sleep(6)
    picture("07 allowed")

    screen.pinch(withScale: 1.6, velocity: 2)
    sleep(3)
    picture("08 larger text")
    screen.pinch(withScale: 0.4, velocity: -2)
    sleep(3)
    screen.pinch(withScale: 0.4, velocity: -2)
    sleep(3)
    picture("09 smaller text")

    screen.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.3)).press(forDuration: 1.2)
    sleep(2)
    picture("10 selected")
    XCTAssertTrue(item("Copy").waitForExistence(timeout: 5), "the menu of a selection")
    item("Copy").tap()
    sleep(1)

    item("test").tap()
    sleep(5)
    picture("11 another terminal")

    app.buttons["New terminal"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10), "the keyboard")
    sleep(1)
    app.typeText("git status\nls")
    app.buttons["Up"].tap()
    app.buttons["Control C"].tap()
    app.typeText("hi")
    sleep(1)
    picture("12 new terminal")
    app.buttons["Stop typing"].tap()
    sleep(2)
    XCTAssertFalse(app.keyboards.firstMatch.exists, "the keyboard goes away")
    picture("13 watching again")

    app.buttons["Close the terminal"].tap()
    XCTAssertTrue(app.buttons["Terminal"].waitForExistence(timeout: 10), "back where it began")
    XCTAssertEqual(app.state, .runningForeground)
  }

  private var screen: XCUIElement { app.windows.firstMatch }

  /// A tab of the pill or a menu's item, whatever type XCTest sees in it.
  private func item(_ label: String) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", label)).firstMatch
  }

  private func picture(_ name: String) {
    let shot = XCUIScreen.main.screenshot()
    let kept = XCTAttachment(screenshot: shot)
    kept.name = name
    kept.lifetime = .keepAlways
    add(kept)
    if let folder = ProcessInfo.processInfo.environment["PICTURES"] {
      try? shot.pngRepresentation.write(to: URL(fileURLWithPath: folder).appendingPathComponent(name + ".png"))
    }
  }
}
