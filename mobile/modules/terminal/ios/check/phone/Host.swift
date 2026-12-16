import SwiftUI

/// Xcode wants an app to hang a UI test on. The test opens Togle itself.
@main
struct Host: App {
  var body: some Scene {
    WindowGroup { Text("The check opens Togle.") }
  }
}
