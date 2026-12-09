internal import Expo
import UIKit

class SceneDelegate: ExpoAppSceneDelegate {
  private var privacyWindow: UIWindow?

  override func sceneDidEnterBackground(_ scene: UIScene) {
    super.sceneDidEnterBackground(scene)
    guard let windowScene = scene as? UIWindowScene, privacyWindow == nil else { return }
    // UIKit captures the entire scene, including any presented account or pairing sheet.
    let cover = UIWindow(windowScene: windowScene)
    let controller = UIViewController()
    controller.view.backgroundColor = UIColor(named: "LaunchBackground") ?? .systemBackground
    cover.rootViewController = controller
    cover.windowLevel = UIWindow.Level(rawValue: UIWindow.Level.alert.rawValue + 1)
    cover.isHidden = false
    privacyWindow = cover
  }

  override func sceneDidBecomeActive(_ scene: UIScene) {
    privacyWindow?.isHidden = true
    privacyWindow = nil
    super.sceneDidBecomeActive(scene)
  }
}
