import Foundation
import Testing
@testable import CompanionProtocolKit

@Suite struct ProtocolContractDecoderTests {
    private let fixturesDirectory = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Protocol", isDirectory: true)

    @Test func testDecodesEverySharedOutcomeFixture() throws {
        let expectations: [(String, CompanionOutcome)] = [
            ("succeeded.json", .succeeded),
            ("denied.json", .denied),
            ("conflict.json", .conflict),
            ("unknown.json", .unknown),
            ("unsupported-version.json", .unsupportedVersion),
            ("revoked.json", .revoked)
        ]

        for (name, expectedOutcome) in expectations {
            let fixture = try ProtocolContractDecoder.decodeFixture(
                Data(contentsOf: fixturesDirectory.appendingPathComponent(name))
            )

            #expect(fixture.response.outcome == expectedOutcome, "\(name)")
            #expect(fixture.request.requestId == fixture.response.requestId, "\(name)")
            #expect(fixture.request.operationId == fixture.response.operationId, "\(name)")
            #expect(fixture.request.operation == fixture.response.operation, "\(name)")
        }
    }

    @Test func testPreservesOpaqueIdentityStringsExactly() throws {
        let identity = "000000000000000000000000000000000000000123"
        let fixture = try decodedFixture(named: "revoked.json")
        let changed = try replacingRequestIdentity(in: fixture, with: identity)

        let decoded = try ProtocolContractDecoder.decodeFixture(changed)

        #expect(decoded.request.sessionId == identity)
        #expect(decoded.request.sessionId != "123")
    }

    @Test func testRejectsResponseWithMismatchedOperationIdentity() throws {
        let data = try replacingResponseField(
            in: fixtureData(named: "succeeded.json"),
            field: "operationId",
            value: "op-different"
        )

        do {
            _ = try ProtocolContractDecoder.decodeFixture(data)
            Issue.record("expected an error to be thrown")
        } catch {
            #expect(error as? ProtocolContractError == .identityMismatch)

        }
    }

    @Test func testRejectsUnknownSupportedResponseVersion() throws {
        let data = try replacingTopLevelResponseField(
            in: fixtureData(named: "succeeded.json"),
            field: "schemaVersion",
            value: 2
        )

        do {
            _ = try ProtocolContractDecoder.decodeFixture(data)
            Issue.record("expected an error to be thrown")
        } catch {
            #expect(error as? ProtocolContractError == .unsupportedVersion)

        }
    }

    @Test func testRejectsFixtureClaimingAvailableCapability() throws {
        let data = try replacingNestedValue(
            in: fixtureData(named: "capability-handshake.json"),
            path: ["response", "body", "capabilities", "0", "status"],
            value: "available"
        )

        do {
            _ = try ProtocolContractDecoder.decodeHandshake(data, boundTo: fixtureIdentity())
            Issue.record("expected an error to be thrown")
        } catch {
            #expect(error as? ProtocolContractError == .capabilityNotPending)

        }
    }

    @Test func testDecodesHandshakeAsPendingAndBounded() throws {
        let data = try fixtureData(named: "capability-handshake.json")

        let handshake = try ProtocolContractDecoder.decodeHandshake(data, boundTo: fixtureIdentity())

        #expect(handshake.body.executor.executorId == "executor-demo-001")
        #expect(handshake.body.device.state == .pending)
        #expect(!(handshake.body.capabilities.isEmpty))
        #expect(handshake.body.capabilities.allSatisfy { $0.status == .pending })
        #expect(handshake.body.limits.maxRequestBytes == 65_536)
        #expect(handshake.body.limits.maxEventsPerPage == 1_000)
        #expect(handshake.body.limits.maxStreamSeconds == 55)
        #expect(handshake.body.limits.grantSeconds == 300)
    }

    @Test func testRejectsHandshakeFromAnotherConfirmedExecutorIdentity() throws {
        let original = try fixtureData(named: "capability-handshake.json")
        for path in [["response", "body", "executor", "executorId"], ["response", "body", "executor", "identityKeyId"]] {
            let data = try replacingNestedValue(in: original, path: path, value: "executor-other")
            do {
                _ = try ProtocolContractDecoder.decodeHandshake(data, boundTo: fixtureIdentity())
                Issue.record("expected an error to be thrown")
            } catch {
                #expect(error as? ProtocolContractError == .identityMismatch)

            }
        }
    }

    private func fixtureIdentity() throws -> LocalNetworkIdentity {
        try LocalNetworkIdentity(
            endpoint: URL(string: "https://mac-mini.local:8443/api/companion/envelope")!,
            executorId: "executor-demo-001",
            identityKeyId: "executor-key-demo-001",
            certificateSHA256: String(repeating: "a", count: 64)
        )
    }

    private func fixtureData(named name: String) throws -> Data {
        try Data(contentsOf: fixturesDirectory.appendingPathComponent(name))
    }

    private func decodedFixture(named name: String) throws -> CompanionFixture {
        try ProtocolContractDecoder.decodeFixture(fixtureData(named: name))
    }

    private func replacingRequestIdentity(
        in fixture: CompanionFixture,
        with identity: String
    ) throws -> Data {
        var object = try JSONSerialization.jsonObject(with: try JSONEncoder().encode(fixture)) as! [String: Any]
        var request = object["request"] as! [String: Any]
        request["sessionId"] = identity
        object["request"] = request
        return try JSONSerialization.data(withJSONObject: object)
    }

    private func replacingResponseField(
        in data: Data,
        field: String,
        value: String
    ) throws -> Data {
        try replacingTopLevelResponseField(in: data, field: field, value: value)
    }

    private func replacingTopLevelResponseField(
        in data: Data,
        field: String,
        value: Any
    ) throws -> Data {
        var object = try JSONSerialization.jsonObject(with: data) as! [String: Any]
        var response = object["response"] as! [String: Any]
        response[field] = value
        object["response"] = response
        return try JSONSerialization.data(withJSONObject: object)
    }

    private func replacingNestedValue(
        in data: Data,
        path: [String],
        value: Any
    ) throws -> Data {
        var object = try JSONSerialization.jsonObject(with: data) as! [String: Any]
        object = try replacing(object, path: path, value: value)
        return try JSONSerialization.data(withJSONObject: object)
    }

    private func replacing(
        _ object: [String: Any],
        path: [String],
        value: Any
    ) throws -> [String: Any] {
        var result = object
        let key = try #require(path.first)
        let remainder = Array(path.dropFirst())

        if remainder.isEmpty {
            result[key] = value
        } else if let next = path.dropFirst().first, let index = Int(next) {
            let array = try #require(result[key] as? [[String: Any]])
            var mutableArray = array
            mutableArray[index] = try replacing(mutableArray[index], path: Array(remainder.dropFirst()), value: value)
            result[key] = mutableArray
        } else {
            var child = try #require(result[key] as? [String: Any])
            child = try replacing(child, path: remainder, value: value)
            result[key] = child
        }
        return result
    }
}
