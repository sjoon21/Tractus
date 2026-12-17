import Foundation

public struct LevelMeter {
    public static let floor = -100.0
    private var sumSquares = 0.0
    private var count = 0

    public init() {}

    public mutating func add(_ samples: [Int16]) {
        for s in samples { let v = Double(s); sumSquares += v * v }
        count += samples.count
    }

    public mutating func take() -> Double {
        defer { sumSquares = 0; count = 0 }
        return Self.dbfs(sumSquares: sumSquares, count: count)
    }

    public static func dbfs(sumSquares: Double, count: Int) -> Double {
        guard count > 0, sumSquares > 0 else { return floor }
        let rms = (sumSquares / Double(count)).squareRoot() / 32768
        return max(floor, (20 * log10(rms) * 10).rounded() / 10)
    }
}

public struct ZeroDetector {
    public let threshold: Int
    private var run = 0
    private var fired = false
    private var sawSignal = false

    public init(threshold: Int = 5 * WavWriter.sampleRate) { self.threshold = threshold }

    public mutating func feed(_ samples: [Int16]) -> Bool {
        guard !sawSignal else { return false }
        if samples.contains(where: { $0 != 0 }) {
            sawSignal = true
            return false
        }
        run += samples.count
        guard !fired, run >= threshold else { return false }
        fired = true
        return true
    }
}
