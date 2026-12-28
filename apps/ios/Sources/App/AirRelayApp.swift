import SwiftUI

@main
struct AirRelayApp: App {
    @StateObject private var coordinator = AirRelayCoordinator()

    var body: some Scene {
        WindowGroup {
            ContentView(coordinator: coordinator)
        }
    }
}
