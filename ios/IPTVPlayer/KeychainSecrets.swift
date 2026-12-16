import Foundation
import Security

/// Passwords (and playlist links, which usually contain the login) kept in the
/// iOS Keychain, readable only on this device and only after it was unlocked
/// once since starting up. They are never in the app's files or backups.
final class KeychainSecrets: SecretStore, @unchecked Sendable {
    private let service: String
    private let lock = NSLock()

    init(service: String = "io.github.andeznp.iptvplayer.secrets") {
        self.service = service
    }

    private func base(_ key: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: key,
        ]
    }

    func get(key: String) -> String? {
        lock.lock()
        defer { lock.unlock() }
        var q = base(key)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess,
              let data = out as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    func set(key: String, value: String) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        let data = Data(value.utf8)
        let attrs: [String: Any] = [
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        let status = SecItemUpdate(base(key) as CFDictionary, attrs as CFDictionary)
        if status == errSecSuccess { return true }
        guard status == errSecItemNotFound else { return false }
        var add = base(key)
        add.merge(attrs) { _, new in new }
        return SecItemAdd(add as CFDictionary, nil) == errSecSuccess
    }

    func delete(key: String) {
        lock.lock()
        defer { lock.unlock() }
        SecItemDelete(base(key) as CFDictionary)
    }
}
