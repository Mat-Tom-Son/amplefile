import Foundation
import ApplicationServices

struct BridgeFailure: Error {
    let message: String
    let code: String
}

/// A responder may act before returning an IPC error. Dispatch once and only
/// permit a different mechanism when the API explicitly reports unsupported.
func dispatchAXMutation(_ operation: String, dispatch: () -> AXError) throws -> Bool {
    switch dispatch() {
    case .success: return true
    case .actionUnsupported, .notImplemented: return false
    case .invalidUIElement:
        throw BridgeFailure(message: "The accessibility target is stale. Observe again.", code: "stale_ref")
    case .apiDisabled:
        throw BridgeFailure(message: "Accessibility permission is unavailable.", code: "permission_denied")
    case .illegalArgument:
        throw BridgeFailure(message: "The accessibility operation rejected its arguments.", code: "invalid_args")
    default:
        throw BridgeFailure(message: "\(operation) may have taken effect. Observe again before continuing; do not repeat it automatically.", code: "interrupted_unknown")
    }
}

/// A value write answers "this attribute cannot be set" (or rejects the value)
/// before acting. Those refusals are as certain as an unsupported action; every
/// other error is still ambiguous and stops.
func dispatchAXValueWrite(_ operation: String, dispatch: () -> AXError) throws -> Bool {
    try dispatchAXMutation(operation) {
        switch dispatch() {
        case .attributeUnsupported, .illegalArgument: return .actionUnsupported
        case let status: return status
        }
    }
}

/// How one attribute read turned out. Unsupported or empty attributes, and
/// non-text values (the numbers on checkboxes, sliders and scroll bars), are
/// known to hold no text. A destroyed element is gone. Only a failed read
/// (a busy or unresponsive app) leaves the answer unknown.
enum AXTextRead: Equatable {
    case string(String)
    case empty
    case withheld
    case gone
    case unknown

    init(status: AXError, value: CFTypeRef?) {
        switch status {
        case .success: self = (value as? String).map { .string($0) } ?? .unknown
        case .attributeUnsupported, .noValue: self = .empty
        case .invalidUIElement: self = .gone
        default: self = .unknown
        }
    }

    var stringValue: String? {
        if case .string(let value) = self { return value }
        return nil
    }

    var text: String? {
        switch self {
        case .string(let value): return value
        case .empty: return ""
        case .withheld, .gone, .unknown: return nil
        }
    }
}

/// Values and selected text are private until the app identifies the control.
func axControlText(role: AXTextRead, subrole: AXTextRead, read: () -> AXTextRead) -> AXTextRead {
    if role == .gone || subrole == .gone { return .gone }
    guard let role = role.text, !role.isEmpty, let subrole = subrole.text else { return .unknown }
    if role == "AXSecureTextField" || subrole == "AXSecureTextField" { return .withheld }
    return read()
}

/// Whether one element satisfies a wait condition: true, false, or nil when a
/// failed read leaves it unknown. A destroyed element no longer satisfies it,
/// and a password field's value is never read, so it never matches a value.
func axConditionMatch(role expectedRole: String?, text: String?, value expectedValue: String?,
    read: (CFString) -> AXTextRead) -> Bool? {
    let roleRead = read(kAXRoleAttribute as CFString)
    if roleRead == .gone { return false }
    guard let role = roleRead.text else { return nil }
    if let expectedRole, !expectedRole.isEmpty, role != expectedRole { return false }
    let wantsText = text?.isEmpty == false, wantsValue = expectedValue?.isEmpty == false
    guard wantsText || wantsValue else { return true }
    let valueRead = axControlText(role: roleRead, subrole: read(kAXSubroleAttribute as CFString)) {
        read(kAXValueAttribute as CFString)
    }
    if valueRead == .gone { return false }
    if let expectedValue, wantsValue {
        if valueRead == .withheld { return false }
        guard let value = valueRead.text else { return nil }
        if value.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() != expectedValue { return false }
    }
    if let text, wantsText {
        let parts = [read(kAXTitleAttribute as CFString), read(kAXDescriptionAttribute as CFString), valueRead]
        if parts.contains(.gone) { return false }
        // Any readable part that contains the text settles it; otherwise an
        // unreadable part leaves it unknown.
        if parts.contains(where: { $0.text?.lowercased().contains(text) == true }) { return true }
        if parts.contains(.unknown) { return nil }
        return false
    }
    return true
}

/// Text can land after the input call returns. Read again for a short settle
/// window before concluding it did not, so a late value is not mistaken for a
/// missing one (which would invite a duplicate retry).
func axSettledRead(attempts: Int, read: () -> String?, done: (String) -> Bool, pause: () throws -> Void) rethrows -> String? {
    var value = read(), remaining = attempts
    while let current = value, !done(current), remaining > 0 {
        try pause()
        remaining -= 1
        value = read()
    }
    return value
}

struct AXControlIdentity {
    let pid: Int32
    let processInstance: String?
    let role: String
    let subrole: String?
    let identifier: String?
    let title: String?
    let description: String?

    func matches(_ live: AXControlIdentity) -> Bool {
        func unchanged<T: Equatable>(_ saved: T?, _ actual: T?) -> Bool {
            saved.map { $0 == actual } ?? true
        }
        guard pid == live.pid, role == live.role,
              unchanged(processInstance, live.processInstance), unchanged(subrole, live.subrole),
              unchanged(identifier, live.identifier) else { return false }
        // Unknown optional attributes are not empty strings. Recheck every
        // readable identity field, without requiring a field the app never supplied.
        if let identifier, !identifier.isEmpty { return true }
        return unchanged(title, live.title) && unchanged(description, live.description)
    }
}

/// Keep failed optional reads separate from known empty attributes. A live
/// process and readable role identify the retained object; optional evidence
/// is compared only when it was actually captured.
func captureAXControlIdentity(pid: Int32?, processInstance: String?, role: AXTextRead,
    subrole: AXTextRead, identifier: AXTextRead, title: AXTextRead, description: AXTextRead) -> AXControlIdentity? {
    guard let pid, let role = role.text, !role.isEmpty else { return nil }
    return AXControlIdentity(pid: pid, processInstance: processInstance, role: role,
        subrole: subrole.text, identifier: identifier.text, title: title.text, description: description.text)
}

/// Retain the actual object and parent chain. Never search for a replacement
/// by label, geometry or proximity after a saved control disappears.
///
/// The retained object must still answer. Whatever the observation could read
/// (its identity, its parent chain up to the application) must be unchanged
/// and must still lead to the observed root. When the observation could not
/// read one of them, the retained object itself remains the evidence, as it
/// was before identities were recorded.
func pinnedAXTargetMatches<Element>(saved: AXControlIdentity?, live: AXControlIdentity?,
    savedParents: [Element]?, liveParents: [Element]?, target: Element, root: Element?,
    same: (Element, Element) -> Bool) -> Bool {
    guard let live else { return false }
    if let saved, !saved.matches(live) { return false }
    guard let savedParents else { return true }
    guard let liveParents, let root, savedParents.count == liveParents.count,
          zip(savedParents, liveParents).allSatisfy({ same($0.0, $0.1) }) else { return false }
    return same(target, root) || liveParents.contains(where: { same($0, root) })
}

func axBatchOutcome(_ outcomes: [String]) -> String {
    outcomes.contains("unknown") ? "unknown" : outcomes.contains("didnt") ? "didnt" : "worked"
}

struct AXTreeTraversal<Node> {
    let nodes: [Node]
    /// The depth or node limit stopped the walk before the whole tree.
    let cut: Bool
    /// A child list could not be read.
    let readFailed: Bool
}

func boundedAXTree<Node, Identity: Hashable>(root: Node, maxDepth: Int, maxNodes: Int,
    identity: (Node) -> Identity, children: (Node) -> (nodes: [Node], complete: Bool)) -> AXTreeTraversal<Node> {
    let limit = max(1, maxNodes)
    var queue = [(root, 0)], output: [Node] = [], seen = Set<Identity>()
    var index = 0, cut = false, readFailed = false
    while index < queue.count {
        let (node, depth) = queue[index]
        index += 1
        guard seen.insert(identity(node)).inserted else { continue }
        output.append(node)
        let read = children(node)
        if !read.complete { readFailed = true }
        if depth >= maxDepth {
            if !read.nodes.isEmpty { cut = true }
            continue
        }
        for child in read.nodes {
            if queue.count >= limit { cut = true; break }
            queue.append((child, depth + 1))
        }
    }
    return AXTreeTraversal(nodes: output, cut: cut, readFailed: readFailed)
}
