import Observation
import UIKit

/// The TV screen, when one is connected through AirPlay screen mirroring or a
/// cable. The player moves its video there and keeps its controls on the phone.
@MainActor
@Observable
final class ExternalDisplay {
    static let shared = ExternalDisplay()

    /// Full-screen black view on the TV that the video is placed in.
    private(set) var host: UIView?
    /// Called when the TV's view appears or goes away.
    var onChange: [UUID: @MainActor () -> Void] = [:]

    func connect(_ view: UIView) {
        host = view
        onChange.values.forEach { $0() }
    }

    func disconnect(_ view: UIView) {
        guard host === view else { return }
        host = nil
        onChange.values.forEach { $0() }
    }
}

/// Scene for the TV. Shows the app's name until a channel plays.
final class ExternalDisplaySceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var host: UIView?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        let vc = UIViewController()
        vc.view.backgroundColor = .black
        let label = UILabel()
        label.text = "IPTV Player"
        label.textColor = UIColor(white: 1, alpha: 0.5)
        label.font = .systemFont(ofSize: 40, weight: .semibold)
        label.translatesAutoresizingMaskIntoConstraints = false
        vc.view.addSubview(label)
        NSLayoutConstraint.activate([
            label.centerXAnchor.constraint(equalTo: vc.view.centerXAnchor),
            label.centerYAnchor.constraint(equalTo: vc.view.centerYAnchor),
        ])
        let host = UIView(frame: vc.view.bounds)
        host.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        host.backgroundColor = .clear
        vc.view.addSubview(host)
        window.rootViewController = vc
        window.isHidden = false
        self.window = window
        self.host = host
        ExternalDisplay.shared.connect(host)
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        if let host { ExternalDisplay.shared.disconnect(host) }
        host = nil
        window = nil
    }
}
