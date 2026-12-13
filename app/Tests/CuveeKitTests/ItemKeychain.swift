import Foundation
import Security
import Synchronization

@testable import CuveeKit

/// A Keychain in memory, holding generic password items by service and
/// account, for the vault's tests: no test touches the real Keychain. A
/// test can make one call on one service answer a status of its own, and
/// reads every call made, by service.
final class ItemKeychain: Sendable {
    struct Item: Equatable {
        var data: Data
        var attributes: [String: String]
        var generic: Data?
    }

    enum Call: String, Sendable {
        case find, update, add, delete, attributes
    }

    private struct State {
        var items: [String: Item] = [:]
        var answers: [String: OSStatus] = [:]
        var calls: [(Call, String)] = []
        /// Data the next finds of a service give in place of the item's,
        /// one each.
        var swapped: [String: [Data]] = [:]
        /// Work run once before the next such call, as another process
        /// acting meanwhile.
        var before: [String: @Sendable () -> Void] = [:]
    }

    private let state = Mutex(State())

    /// The items, by service.
    var items: [String: Item] { state.withLock { $0.items } }

    /// Every call made, as call and service.
    var calls: [(Call, String)] { state.withLock { $0.calls } }

    /// The calls made on `service`.
    func calls(on service: String) -> [Call] { calls.filter { $0.1 == service }.map(\.0) }

    /// Makes every `call` on `service` answer `status` until set again;
    /// nil takes it back.
    func answer(_ call: Call, on service: String, with status: OSStatus?) {
        state.withLock { $0.answers["\(call.rawValue) \(service)"] = status }
    }

    /// Makes the next find of `service` give `data` in place of the item's.
    func swapNextFind(of service: String, with data: Data) {
        state.withLock { $0.swapped[service, default: []].append(data) }
    }

    /// Runs `work` once, just before the next `call` on `service`.
    func before(_ call: Call, on service: String, run work: @escaping @Sendable () -> Void) {
        state.withLock { $0.before["\(call.rawValue) \(service)"] = work }
    }

    func put(_ data: Data, service: String, generic: Data? = nil) {
        state.withLock { $0.items[service] = Item(data: data, attributes: [:], generic: generic) }
    }

    func remove(service: String) {
        state.withLock { _ = $0.items.removeValue(forKey: service) }
    }

    var keychain: KeychainCalls {
        KeychainCalls(
            find: { query in
                self.call(.find, query) { state, service in
                    guard let item = state.items[service] else { return (errSecItemNotFound, nil) }
                    if var swapped = state.swapped[service], !swapped.isEmpty {
                        let data = swapped.removeFirst()
                        state.swapped[service] = swapped
                        return (errSecSuccess, data)
                    }
                    return (errSecSuccess, item.data)
                }
            },
            update: { query, changes in
                self.call(.update, query) { state, service in
                    guard var item = state.items[service] else { return (errSecItemNotFound, nil) }
                    if let data = changes[kSecValueData as String] as? Data { item.data = data }
                    if let generic = changes[kSecAttrGeneric as String] as? Data { item.generic = generic }
                    state.items[service] = item
                    return (errSecSuccess, nil)
                }.0
            },
            add: { attributes in
                self.call(.add, attributes) { state, service in
                    guard state.items[service] == nil else { return (errSecDuplicateItem, nil) }
                    let text = Dictionary(uniqueKeysWithValues: attributes.map { ($0.key, "\($0.value)") })
                    state.items[service] = Item(
                        data: attributes[kSecValueData as String] as? Data ?? Data(), attributes: text,
                        generic: attributes[kSecAttrGeneric as String] as? Data)
                    return (errSecSuccess, nil)
                }.0
            },
            delete: { query in
                self.call(.delete, query) { state, service in
                    state.items.removeValue(forKey: service) == nil ? (errSecItemNotFound, nil) : (errSecSuccess, nil)
                }.0
            },
            attributes: { query in
                let (status, generic) = self.call(.attributes, query) { state, service in
                    guard let item = state.items[service] else { return (errSecItemNotFound, nil) }
                    return (errSecSuccess, item.generic ?? Data())
                }
                guard status == errSecSuccess else { return (status, nil) }
                return (status, [kSecAttrGeneric as String: generic as Any])
            })
    }

    private func call(
        _ call: Call, _ query: [String: Any], _ act: (inout State, String) -> (OSStatus, Data?)
    ) -> (OSStatus, Data?) {
        let service = query[kSecAttrService as String] as? String ?? ""
        let work = state.withLock { $0.before.removeValue(forKey: "\(call.rawValue) \(service)") }
        work?()
        return state.withLock { state in
            state.calls.append((call, service))
            if let status = state.answers["\(call.rawValue) \(service)"] { return (status, nil) }
            return act(&state, service)
        }
    }
}
