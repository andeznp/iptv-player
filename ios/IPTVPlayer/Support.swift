import Foundation
import SwiftUI

let favoritesId = "__favorites__"
let allId = "__all__"

/// Runs a call into the Rust core off the main thread (every core call may
/// block on the network or the disk).
func io<T: Sendable>(_ work: @escaping @Sendable () -> T) async -> T {
    await Task.detached(priority: .userInitiated) { work() }.value
}

func ioThrowing<T: Sendable>(_ work: @escaping @Sendable () throws -> T) async throws -> T {
    try await Task.detached(priority: .userInitiated) { try work() }.value
}

func nowSeconds() -> Int64 { Int64(Date().timeIntervalSince1970) }

extension Error {
    /// The core's own message, without Swift's enum decoration.
    var userMessage: String {
        if let e = self as? CoreError {
            switch e {
            case .Login(let m), .Network(let m), .Other(let m): return m
            }
        }
        return localizedDescription
    }

    var isLoginError: Bool {
        if case .Login? = self as? CoreError { return true }
        return false
    }
}

extension ChannelInfo: Identifiable {
    public var id: UInt32 { index }
}

extension CategoryInfo: Identifiable {}

extension Program {
    func progress(at now: Int64) -> Double {
        guard stop > start else { return 0 }
        return min(max(Double(now - start) / Double(stop - start), 0), 1)
    }

    func isLive(at now: Int64) -> Bool { start <= now && now < stop }
}

private let timeFormatter: DateFormatter = {
    let f = DateFormatter()
    f.timeStyle = .short
    f.dateStyle = .none
    return f
}()

/// "20:30" or "8:30 PM", as the phone is set.
func formatTime(_ ts: Int64) -> String {
    timeFormatter.string(from: Date(timeIntervalSince1970: TimeInterval(ts)))
}

/// A channel logo on a rounded tile, with a TV symbol until (or unless) it loads.
struct LogoView: View {
    let url: String?
    var size: CGFloat = 48

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 8).fill(Color(.secondarySystemFill))
            Image(systemName: "tv").font(.system(size: size * 0.4)).foregroundStyle(.secondary)
            if let s = url, !s.isEmpty, let u = URL(string: s) {
                AsyncImage(url: u) { phase in
                    if let image = phase.image {
                        image.resizable().scaledToFit().padding(3)
                    }
                }
            }
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .accessibilityHidden(true)
    }
}

/// Thin progress line for a program that's on now.
struct ProgramProgress: View {
    let value: Double
    var tint: Color = .accentColor

    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Capsule().fill(Color(.systemFill))
                Capsule().fill(tint).frame(width: g.size.width * value)
            }
        }
        .frame(height: 3)
        .accessibilityHidden(true)
    }
}
