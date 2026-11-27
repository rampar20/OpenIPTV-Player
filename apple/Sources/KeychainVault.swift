import Foundation
import Security

/// Apple's side of core's `SecretStore`: passwords and login addresses go to the Keychain,
/// kept on this device only. If a value cannot be stored, core keeps it in the settings file.
final class KeychainVault: SecretVault {
    private let service = "org.openiptv.player"

    func get(name: String) -> String? {
        var query = item(name)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess,
              let data = result as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    func set(name: String, value: String) -> Bool {
        let data = Data(value.utf8)
        let status = SecItemUpdate(item(name) as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if status == errSecSuccess { return true }
        guard status == errSecItemNotFound else { return false }
        var add = item(name)
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        return SecItemAdd(add as CFDictionary, nil) == errSecSuccess
    }

    func delete(name: String) {
        _ = SecItemDelete(item(name) as CFDictionary)
    }

    private func item(_ name: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: name,
        ]
    }
}
