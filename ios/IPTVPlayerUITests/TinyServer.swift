import Foundation
import Network

/// A tiny local web server standing in for an IPTV provider: a playlist and a
/// TV guide over plain HTTP. Stream links answer 404, like a refused channel.
final class TinyServer {
    private let listener: NWListener
    private let queue = DispatchQueue(label: "tiny-server")
    private(set) var port: UInt16 = 0
    var routes: [String: (type: String, body: String)] = [:]

    init() throws {
        listener = try NWListener(using: .tcp, on: .any)
        listener.newConnectionHandler = { [weak self] conn in self?.serve(conn) }
        let ready = DispatchSemaphore(value: 0)
        listener.stateUpdateHandler = { state in
            if case .ready = state { ready.signal() }
        }
        listener.start(queue: queue)
        _ = ready.wait(timeout: .now() + 10)
        port = listener.port?.rawValue ?? 0
    }

    var base: String { "http://127.0.0.1:\(port)" }

    func stop() { listener.cancel() }

    private func serve(_ conn: NWConnection) {
        conn.start(queue: queue)
        conn.receive(minimumIncompleteLength: 1, maximumLength: 64 * 1024) { [weak self] data, _, _, _ in
            let request = data.flatMap { String(data: $0, encoding: .utf8) } ?? ""
            let target = request.split(separator: " ").dropFirst().first.map(String.init) ?? "/"
            let path = String(target.split(separator: "?").first ?? "/")
            let route = self?.routes[path]
            let body = Data((route?.body ?? "Not found").utf8)
            let head = "HTTP/1.1 \(route == nil ? "404 Not Found" : "200 OK")\r\n"
                + "Content-Type: \(route?.type ?? "text/plain")\r\n"
                + "Content-Length: \(body.count)\r\nConnection: close\r\n\r\n"
            conn.send(content: Data(head.utf8) + body, completion: .contentProcessed { _ in conn.cancel() })
        }
    }
}
