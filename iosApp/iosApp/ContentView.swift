import SwiftUI
import UIKit
import SupernotesKit

/// Hosts the shared Compose UI; the ink canvas inside it is a native UIKit view.
struct ContentView: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> UIViewController {
        MainViewControllerKt.MainViewController()
    }

    func updateUIViewController(_ uiViewController: UIViewController, context: Context) {}
}
