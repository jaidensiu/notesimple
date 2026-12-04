import SwiftUI

@main
struct iOSApp: App {
    var body: some Scene {
        WindowGroup {
            ContentView()
                .ignoresSafeArea() // edge to edge; Compose pads content with the safe-area insets itself
        }
    }
}
