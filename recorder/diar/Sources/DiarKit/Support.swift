import Foundation

public struct UsageError: Error, CustomStringConvertible {
    public let description: String
}

// Quirk: JSONSerialization은 0.24를 0.23999999999999999로 쓴다.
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
