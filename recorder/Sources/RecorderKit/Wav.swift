import Foundation

public final class WavWriter {
    public static let sampleRate = 48_000
    public static let headerInterval = sampleRate / 4
    public static let maxLag = sampleRate / 2
    var maxFrames = (Int(UInt32.max) - 36) / 2

    public let url: URL
    public private(set) var frames = 0
    private var fd: Int32
    private var unflushed = 0

    public init(url: URL) throws {
        self.url = url
        fd = open(url.path, O_WRONLY | O_CREAT | O_TRUNC, 0o644)
        guard fd >= 0 else { throw WavError.io("열기 실패 \(url.path): \(String(cString: strerror(errno)))") }
        try writeAll(Self.header(dataBytes: 0))
    }

    public func append(_ samples: [Int16]) throws {
        guard fd >= 0, !samples.isEmpty else { return }
        guard frames + samples.count <= maxFrames else { throw WavError.io("\(url.lastPathComponent)가 WAV 크기 상한(4 GiB)에 닿았습니다") }
        try samples.withUnsafeBytes { try writeAll($0) }
        frames += samples.count
        unflushed += samples.count
        if unflushed >= Self.headerInterval { try updateHeader() }
    }

    public func append(_ samples: [Int16], endingAt endFrame: Int, realign: Bool = false) throws {
        var lag = endFrame - samples.count - frames
        if lag > 0, realign || frames == 0 || lag > Self.maxLag {
            while lag > 0 {
                let n = min(lag, Self.sampleRate)
                try append([Int16](repeating: 0, count: n))
                lag -= n
            }
        }
        try append(samples)
    }

    public func updateHeader() throws {
        guard fd >= 0 else { return }
        let dataBytes = UInt32(frames * 2)
        for (offset, value) in [(4, 36 + dataBytes), (40, dataBytes)] {
            var le = value.littleEndian
            guard pwrite(fd, &le, 4, off_t(offset)) == 4 else { throw WavError.io("헤더 갱신 실패: \(String(cString: strerror(errno)))") }
        }
        unflushed = 0
    }

    public func close() throws {
        guard fd >= 0 else { return }
        defer { Darwin.close(fd); fd = -1 }
        try updateHeader()
    }

    private func writeAll(_ buf: UnsafeRawBufferPointer) throws {
        var done = 0
        while done < buf.count {
            let n = write(fd, buf.baseAddress! + done, buf.count - done)
            if n < 0 {
                if errno == EINTR { continue }
                throw WavError.io("쓰기 실패 \(url.lastPathComponent): \(String(cString: strerror(errno)))")
            }
            done += n
        }
    }

    private func writeAll(_ data: Data) throws { try data.withUnsafeBytes { try writeAll($0) } }

    public static func header(dataBytes: UInt32) -> Data {
        var d = Data()
        func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        func u16(_ v: UInt16) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        d.append(contentsOf: Array("RIFF".utf8)); u32(36 + dataBytes); d.append(contentsOf: Array("WAVE".utf8))
        d.append(contentsOf: Array("fmt ".utf8)); u32(16); u16(1); u16(1)
        u32(UInt32(sampleRate)); u32(UInt32(sampleRate * 2)); u16(2); u16(16)
        d.append(contentsOf: Array("data".utf8)); u32(dataBytes)
        return d
    }
}

public enum WavError: Error, CustomStringConvertible {
    case io(String)
    public var description: String { if case let .io(m) = self { return m }; return "" }
}
