import Foundation
import Testing
@testable import CompanionProtocolKit

@Suite struct CompanionCoreTests {
    @Test func testEventCursorPreservesExactDecimalStringAndRejectsUnsafeValues() throws {
        let cursor = try EventCursor(rawValue: "00123")
        #expect(cursor.rawValue == "00123")
        do {
            _ = try EventCursor(validating: "-1")
            Issue.record("expected an error to be thrown")
        } catch {
        }
        do {
            _ = try EventCursor(validating: "9007199254740992")
            Issue.record("expected an error to be thrown")
        } catch {
        }
        do {
            _ = try EventCursor(validating: "1.0")
            Issue.record("expected an error to be thrown")
        } catch {
        }
    }

    @Test func testEventPageRequiresStrictlyIncreasingBoundedEvents() throws {
        let first = CompanionEvent(id: "e1", sessionId: "s1", seq: 1, at: "2026-01-01T00:00:00Z", type: "status", kind: "run", schemaVersion: 1)
        let page = try EventPage(items: [first], after: "0", nextAfter: "1", hasMore: false, historyComplete: true, scope: EventScope(workspaceId: "w1", sessionId: "s1"), asOf: "2026-01-01T00:00:00Z", replayExpiresAt: "2026-01-01T00:15:00Z")
        #expect(page.items.count == 1)
        do {
            _ = try EventPage(items: [first, first], after: "0", nextAfter: nil, hasMore: false, historyComplete: true, scope: page.scope, asOf: page.asOf, replayExpiresAt: page.replayExpiresAt)
            Issue.record("expected an error to be thrown")
        } catch {
        }
    }

    @Test func testUnknownMutationIsNeverAutomaticallyRetried() {
        #expect(MutationRetryPolicy.action(for: .unknown) == .reconcileWithoutRetry)
        #expect(MutationRetryPolicy.action(for: .running) == .pollStatusWithoutRetry)
        #expect(MutationRetryPolicy.action(for: .conflict) == .obtainNewGrant)
    }

    @Test func testPairingStateRevocationIsTerminal() throws {
        var state = PairingStateMachine()
        try state.beginPairing()
        try state.pair()
        state.revoke()
        #expect(state.state == .revoked)
        do {
            _ = try state.pair()
            Issue.record("expected an error to be thrown")
        } catch {
            #expect(error as? PairingStateError == .revoked)

        }
    }

    @Test func testLocalNetworkIdentityRejectsPublicAndNonTLSEndpoints() {
        do {
            _ = try LocalNetworkIdentity(endpoint: URL(string: "https://mac-mini.local:8443/api/companion/envelope")!, executorId: "e", identityKeyId: "k", certificateSHA256: String(repeating: "a", count: 64))
        } catch {
            Issue.record("unexpected error: \(error)")
        }
        do {
            _ = try LocalNetworkIdentity(endpoint: URL(string: "https://example.com/api/companion/envelope")!, executorId: "e", identityKeyId: "k", certificateSHA256: String(repeating: "a", count: 64))
            Issue.record("expected an error to be thrown")
        } catch {
        }
        do {
            _ = try LocalNetworkIdentity(endpoint: URL(string: "http://mac-mini.local/api/companion/envelope")!, executorId: "e", identityKeyId: "k", certificateSHA256: String(repeating: "a", count: 64))
            Issue.record("expected an error to be thrown")
        } catch {
        }
    }

    @Test func testTLSFingerprintMustBeLowercaseSHA256() {
        do {
            _ = try LocalNetworkIdentity(endpoint: URL(string: "https://mac-mini.local/api/companion/envelope")!, executorId: "e", identityKeyId: "k", certificateSHA256: "A")
            Issue.record("expected an error to be thrown")
        } catch {
        }
        do {
            _ = try LocalNetworkIdentity(endpoint: URL(string: "https://mac-mini.local/api/companion/envelope")!, executorId: "e", identityKeyId: "k", certificateSHA256: "A" + String(repeating: "a", count: 63))
            Issue.record("expected an error to be thrown")
        } catch {
        }
    }

    @Test func testDiagnosticRedactionDoesNotEchoSensitiveContent() {
        let diagnostic = SanitizedDiagnostic(code: "transport_failure", message: "token sk-123 /Users/dawe/secret.txt prompt: hello stack", requestId: "r1", operationId: "o1")
        #expect(!(diagnostic.message.contains("sk-123")))
        #expect(!(diagnostic.message.contains("/Users/dawe/secret.txt")))
        #expect(!(diagnostic.message.contains("prompt")))
        #expect(!(diagnostic.message.contains("stack")))
        #expect(diagnostic.message.count <= 320)
    }

    @Test func testHTTPClientDoesNotRetryUnknownMutation() async throws {
        let transport = RecordingTransport(response: try JSONDecoder().decode(CompanionResponse.self, from: Data(#"{"protocol":"void.companion.v1","schemaVersion":1,"kind":"response","requestId":"r1","operationId":"o1","operation":"recovery.apply","deviceId":"d","workspaceId":"w","httpStatus":202,"outcome":"unknown","error":{"code":"operation_unknown","message":"status unavailable","retryable":false,"reconcileRequired":true}}"#.utf8)))
        let client = CompanionHTTPClient(transport: transport)
        let request = CompanionRequest(protocolIdentifier: CompanionProtocol.identifier, schemaVersion: 1, kind: "request", requestId: "r1", operationId: "o1", operation: "recovery.apply", deviceId: "d", workspaceId: "w", sessionId: nil, idempotencyKey: "i", issuedAt: "2026-01-01T00:00:00Z", expiresAt: "2026-01-01T00:01:00Z", bodyDigest: "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a", body: .object([:]))
        let response = try await client.send(request)
        #expect(response.outcome == CompanionOutcome.unknown)
        let requestCount = await transport.requestCount
        #expect(requestCount == 1)
    }

    @Test func testKeychainStoreProtocolCanBeBackedByTestDouble() async throws {
        let store = TestKeychainStore()
        try await store.write(Data("credential".utf8), account: "device")
        let value = try await store.read(account: "device")
        #expect(value == Data("credential".utf8))
        try await store.delete(account: "device")
        let deleted = try await store.read(account: "device")
        #expect(deleted == nil)
    }
}

private actor RecordingTransport: HTTPTransport {
    let boundEndpoint = URL(string: "https://mac-mini.local")!
    private(set) var requestCount = 0
    let response: CompanionResponse

    init(response: CompanionResponse) { self.response = response }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        requestCount += 1
        return (try JSONEncoder().encode(response), HTTPURLResponse(url: boundEndpoint, statusCode: 202, httpVersion: nil, headerFields: nil)!)
    }
}

private actor TestKeychainStore: KeychainStore {
    private var values: [String: Data] = [:]
    func read(account: String) async throws -> Data? { values[account] }
    func write(_ data: Data, account: String) async throws { values[account] = data }
    func delete(account: String) async throws { values[account] = nil }
}
