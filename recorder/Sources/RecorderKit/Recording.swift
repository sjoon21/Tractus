import Foundation

public enum Command: Equatable {
    case bookmark
    case memo(String)
    case pause
    case resume
    case mute
    case unmute
    case stop
    case editMark(Int, String)
    case deleteMark(Int)

    public static func parse(_ line: String) -> Command? {
        let s = line.trimmingCharacters(in: .whitespacesAndNewlines)
        switch s {
        case "bookmark": return .bookmark
        case "stop": return .stop
        case "pause": return .pause
        case "resume": return .resume
        case "mute": return .mute
        case "unmute": return .unmute
        default:
            if s.hasPrefix("memo ") {
                let text = s.dropFirst(5).trimmingCharacters(in: .whitespaces)
                return text.isEmpty ? nil : .memo(text)
            }
            if s.hasPrefix("mark_delete ") {
                guard let i = Int(s.dropFirst(12).trimmingCharacters(in: .whitespaces)), i >= 0 else { return nil }
                return .deleteMark(i)
            }
            if s.hasPrefix("mark_edit ") {
                let rest = s.dropFirst(10)
                guard let space = rest.firstIndex(of: " "), let i = Int(rest[..<space]), i >= 0 else { return nil }
                let text = rest[space...].trimmingCharacters(in: .whitespaces)
                return text.isEmpty ? nil : .editMark(i, text)
            }
            return nil
        }
    }
}

public struct UsageError: Error, CustomStringConvertible {
    public let description: String
}

public struct RecordOptions: Equatable {
    public var out: String
    public var mic = true
    public var system = true
    public var fake = false
    public var echoCancel = false

    public init(out: String) { self.out = out }

    public static func parse(_ args: [String]) throws -> RecordOptions {
        var out: String?
        var o = RecordOptions(out: "")
        var i = 0
        while i < args.count {
            switch args[i] {
            case "--out":
                i += 1
                guard i < args.count else { throw UsageError(description: "--out에 디렉터리가 필요합니다") }
                out = args[i]
            case "--no-mic": o.mic = false
            case "--no-system": o.system = false
            case "--fake": o.fake = true
            case "--echo-cancel": o.echoCancel = true
            default: throw UsageError(description: "알 수 없는 인수: \(args[i])")
            }
            i += 1
        }
        guard let out else { throw UsageError(description: "--out이 필요합니다") }
        o.out = out
        return o
    }
}

public struct Mark: Equatable {
    public let t: Double
    public let kind: String
    public let text: String?

    public init(t: Double, kind: String, text: String?) { self.t = t; self.kind = kind; self.text = text }

    public var json: [String: Any] { ["t": t, "kind": kind, "text": text ?? NSNull()] }
}

public struct Pause: Equatable {
    public let at: Double
    public let wallStart: String
    public let wallEnd: String

    public init(at: Double, wallStart: String, wallEnd: String) { self.at = at; self.wallStart = wallStart; self.wallEnd = wallEnd }

    public var json: [String: Any] { ["at": at, "wall_start": wallStart, "wall_end": wallEnd] }
}

public struct Mute: Equatable {
    public let at: Double
    public let until: Double

    public init(at: Double, until: Double) { self.at = at; self.until = until }

    public var json: [String: Any] { ["at": at, "until": until] }
}

public struct RecordingInfo {
    public var startedAt: String
    public var duration: Double?
    public var tracks: [String: String]
    public var marks: [Mark] = []
    public var pauses: [Pause] = []
    public var mutes: [Mute] = []
    public var echoCancel: Bool

    public init(startedAt: String, tracks: [String: String], echoCancel: Bool = false) {
        self.startedAt = startedAt; self.tracks = tracks; self.echoCancel = echoCancel
    }

    public var json: [String: Any] {
        [
            "schema_version": 1,
            "started_at": startedAt,
            "duration": duration ?? NSNull(),
            "tracks": tracks,
            "marks": marks.map(\.json),
            "pauses": pauses.map(\.json),
            "mutes": mutes.map(\.json),
            "echo_cancel": echoCancel,
        ]
    }

    public func write(to url: URL) throws {
        try jsonData(json, pretty: true).write(to: url, options: .atomic)
    }
}

public func jsonData(_ object: [String: Any], pretty: Bool = false) throws -> Data {
    func clean(_ v: Any) -> Any {
        switch v {
        case let d as Double: return NSDecimalNumber(string: String(d))
        case let a as [Any]: return a.map(clean)
        case let o as [String: Any]: return o.mapValues(clean)
        default: return v
        }
    }
    let options: JSONSerialization.WritingOptions = pretty ? [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes] : [.withoutEscapingSlashes]
    return try JSONSerialization.data(withJSONObject: clean(object), options: options)
}

public func round2(_ x: Double) -> Double { (x * 100).rounded() / 100 }

public func isoLocal(_ date: Date) -> String {
    let f = ISO8601DateFormatter()
    f.timeZone = .current
    f.formatOptions = [.withInternetDateTime]
    return f.string(from: date)
}
