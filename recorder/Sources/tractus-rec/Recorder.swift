import Foundation
import RecorderKit

enum Track: String {
    case mic, system
}

final class Recorder {
    let q = DispatchQueue(label: "tractus.rec")
    let dir: URL
    let fake: Bool
    private var echoCancel: Bool

    private var t0 = ProcessInfo.processInfo.systemUptime
    private var info: RecordingInfo?
    private var writers: [Track: WavWriter] = [:]
    private var meters: [Track: LevelMeter] = [:]
    private var zero = ZeroDetector()
    private var flushSources: [(Double) -> Void] = []
    private var sources: [Track: AudioSource] = [:]
    private var lastSampleAt: [Track: Double] = [:]
    private var realign: Set<Track> = []
    private var failing: Set<Track> = []
    private var timers: [DispatchSourceTimer] = []
    private var stopping = false
    private var pendingRestart: [Track: DispatchWorkItem] = [:]
    private var pausedSince: Double?
    private var pausedTotal = 0.0
    private var pauseWallStart = Date()
    private var pauseAt = 0.0
    private var mutedAt: Double?

    init(dir: URL, fake: Bool, echoCancel: Bool) { self.dir = dir; self.fake = fake; self.echoCancel = echoCancel }

    private var elapsed: Double { (pausedSince ?? ProcessInfo.processInfo.systemUptime) - t0 - pausedTotal }

    func start(_ requested: [Track]) {
        q.sync {
            do {
                try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                for name in requested.map(\.file) + ["recording.json"] where FileManager.default.fileExists(atPath: dir.appendingPathComponent(name).path) {
                    throw WavError.io("이미 녹음 파일이 있습니다: \(dir.appendingPathComponent(name).path)")
                }
            } catch {
                fatal("\(error)")
            }

            let startedAt = Date()
            t0 = ProcessInfo.processInfo.systemUptime
            var active: [Track] = []
            var failed: [(Track, Error)] = []
            for track in requested {
                do {
                    writers[track] = try WavWriter(url: dir.appendingPathComponent(track.file))
                    meters[track] = LevelMeter()
                    try startSource(track)
                    active.append(track)
                } catch {
                    failed.append((track, error))
                }
            }
            for (track, error) in failed {
                // Quirk: 화상회의 앱이 마이크를 잡는 중이면 시작이 실패할 수 있다.
                if track == .mic, !active.isEmpty, sources[.mic] != nil {
                    active.insert(.mic, at: 0)
                    failing.insert(.mic)
                    warning("mic_failed", "마이크 녹음을 시작하지 못했습니다. 계속 다시 연결을 시도합니다: \(error)")
                    continue
                }
                sources.removeValue(forKey: track)?.stop()
                writers[track] = nil
                meters[track] = nil
                try? FileManager.default.removeItem(at: dir.appendingPathComponent(track.file))
                warning("\(track.rawValue)_failed", "\(track == .mic ? "마이크" : "시스템 오디오") 녹음을 시작하지 못했습니다: \(error)")
            }
            guard !active.isEmpty else { fatal("녹음할 수 있는 트랙이 없습니다") }
            if !active.contains(.mic) { echoCancel = false }

            info = RecordingInfo(startedAt: isoLocal(startedAt), tracks: Dictionary(uniqueKeysWithValues: active.map { ($0.rawValue, $0.file) }), echoCancel: echoCancel)
            saveInfo()
            emit(["event": "started", "dir": dir.path, "tracks": active.map(\.rawValue), "sample_rate": WavWriter.sampleRate, "started_at": info!.startedAt, "echo_cancel": echoCancel])
            every(0.25) { [unowned self] in emitLevel() }
        }
    }

    private func startSource(_ track: Track) throws {
        if fake, track == .mic, let until = ProcessInfo.processInfo.environment["TRACTUS_REC_TEST_MIC_FAIL_UNTIL"].flatMap(Double.init) {
            try register(.mic, FlakyFakeMic(until: until, queue: q) { [unowned self] in elapsed })
            return
        }
        if fake {
            let source = FakeSource(frequency: track == .mic ? 440 : 660, gaps: track == .system)
            let tick = { [unowned self] (now: Double) in write(track, source.generate(upTo: now), at: now) }
            every(0.02) { [unowned self] in tick(elapsed) }
            flushSources.append(tick)
            return
        }
        let onChange = { [unowned self] in q.async { self.restartSoon(track) } }
        try register(track, track == .mic ? MicSource(echoCancel: echoCancel, onChange: onChange) : SystemTap(onChange: onChange))
    }

    private func register(_ track: Track, _ source: AudioSource) throws {
        sources[track] = source
        lastSampleAt[track] = elapsed
        try source.start(sink(track))
        syncEchoCancel(source)
    }

    private func syncEchoCancel(_ source: AudioSource) {
        guard echoCancel, let mic = source as? MicSource, !mic.echoCancel else { return }
        echoCancel = false
        if info != nil {
            info!.echoCancel = false
            saveInfo()
        }
    }

    private func sink(_ track: Track) -> SampleSink {
        { [unowned self] samples in q.async { self.ingest(track, samples) } }
    }

    private func restartSoon(_ track: Track) {
        pendingRestart[track]?.cancel()
        let work = DispatchWorkItem { [unowned self] in
            pendingRestart[track] = nil
            restart(track, "장치가 바뀌었습니다")
        }
        pendingRestart[track] = work
        q.asyncAfter(deadline: .now() + 0.3, execute: work)
    }

    private func restart(_ track: Track, _ reason: String) {
        guard !stopping, let source = sources[track] else { return }
        let name = track == .mic ? "마이크" : "시스템 오디오"
        source.stop()
        if pausedSince == nil { realign.insert(track) }
        lastSampleAt[track] = elapsed
        do {
            defer { syncEchoCancel(source) }
            try source.start(sink(track))
            failing.remove(track)
            warning("\(track.rawValue)_restarted", "\(name) 입력을 다시 연결했습니다 (\(reason))")
        } catch {
            log("\(name) 재연결 실패: \(error)")
            if failing.insert(track).inserted {
                warning("\(track.rawValue)_failed", "\(name) 입력이 끊겼고 다시 연결하지 못했습니다. 계속 재시도합니다: \(error)")
            }
        }
    }

    private static let stallSeconds = 2.0

    private func watchdog() {
        for track in sources.keys where elapsed - (lastSampleAt[track] ?? 0) > Self.stallSeconds {
            restart(track, "입력이 \(Int(Self.stallSeconds))초 넘게 끊겼습니다")
        }
    }

    private func ingest(_ track: Track, _ samples: [Int16]) {
        guard !stopping else { return }
        write(track, samples, at: elapsed)
    }

    private func write(_ track: Track, _ samples: [Int16], at now: Double) {
        guard pausedSince == nil, let writer = writers[track], !samples.isEmpty else { return }
        let samples = track == .mic && mutedAt != nil ? [Int16](repeating: 0, count: samples.count) : samples
        do {
            try writer.append(samples, endingAt: Int(now * Double(WavWriter.sampleRate)), realign: realign.remove(track) != nil)
        } catch {
            stop(error: "\(error)")
            return
        }
        lastSampleAt[track] = now
        meters[track]?.add(samples)
        if track == .system, zero.feed(samples) {
            warning("system_zero", "시스템 오디오가 5초 동안 정확히 0입니다. 시스템 설정 > 개인정보 보호 > 화면 및 시스템 오디오 녹음 권한을 확인하세요")
        }
    }

    private func emitLevel() {
        guard pausedSince == nil else { return }
        watchdog()
        emit(["event": "level", "t": round2(elapsed), "mic": meters[.mic]?.take() ?? NSNull(), "system": meters[.system]?.take() ?? NSNull()])
    }

    func handle(_ line: String) {
        guard let command = Command.parse(line) else {
            log("알 수 없는 명령: \(line)")
            return
        }
        switch command {
        case .stop: stop()
        case .pause: pause()
        case .resume: resume()
        case .mute: mute()
        case .unmute: unmute()
        case .bookmark: addMark(Mark(t: round2(elapsed), kind: "bookmark", text: nil))
        case let .memo(text): addMark(Mark(t: round2(elapsed), kind: "memo", text: text))
        case let .editMark(i, text): changeMarks { marks in
            guard marks.indices.contains(i), marks[i].kind == "memo" else { return false }
            marks[i] = Mark(t: marks[i].t, kind: "memo", text: text)
            return true
        }
        case let .deleteMark(i): changeMarks { marks in
            guard marks.indices.contains(i) else { return false }
            marks.remove(at: i)
            return true
        }
        }
    }

    private func pause() {
        guard !stopping, info != nil, pausedSince == nil else { return }
        let at = elapsed
        flushSources.forEach { $0(at) }
        for writer in writers.values {
            do { try writer.updateHeader() } catch { log("\(error)") }
        }
        for track in meters.keys { _ = meters[track]?.take() }
        pausedSince = t0 + pausedTotal + at
        pauseWallStart = Date()
        pauseAt = at
        emit(["event": "paused", "elapsed": round2(at)])
    }

    private func resume() {
        guard !stopping, let since = pausedSince else { return }
        endPause(since: since)
        emit(["event": "resumed", "elapsed": round2(pauseAt)])
    }

    private func endPause(since: Double) {
        pausedTotal += ProcessInfo.processInfo.systemUptime - since
        pausedSince = nil
        info?.pauses.append(Pause(at: round2(pauseAt), wallStart: isoLocal(pauseWallStart), wallEnd: isoLocal(Date())))
        saveInfo()
    }

    private func mute() {
        guard !stopping, info != nil, writers[.mic] != nil, mutedAt == nil else { return }
        let at = elapsed
        flushSources.forEach { $0(at) }
        _ = meters[.mic]?.take()
        mutedAt = at
        emit(["event": "muted", "elapsed": round2(at)])
    }

    private func unmute() {
        guard !stopping, mutedAt != nil else { return }
        let at = elapsed
        flushSources.forEach { $0(at) }
        endMute(at: at)
        emit(["event": "unmuted", "elapsed": round2(at)])
    }

    private func endMute(at: Double) {
        guard let since = mutedAt else { return }
        mutedAt = nil
        info?.mutes.append(Mute(at: round2(since), until: round2(at)))
        saveInfo()
    }

    private func addMark(_ mark: Mark) {
        guard !stopping, info != nil else { return }
        info!.marks.append(mark)
        saveInfo()
        emit(["event": "mark"].merging(mark.json) { a, _ in a })
    }

    private func changeMarks(_ change: (inout [Mark]) -> Bool) {
        guard !stopping, info != nil else { return }
        if change(&info!.marks) { saveInfo() } else { log("메모를 바꾸지 않았습니다: 없는 번호이거나 북마크입니다") }
        emit(["event": "marks", "marks": info!.marks.map(\.json)])
    }

    func stop(error: String? = nil) {
        guard !stopping else { return }
        stopping = true
        let end = elapsed
        flushSources.forEach { $0(end) }
        if let since = pausedSince { endPause(since: since) }
        endMute(at: end)
        sources.values.forEach { $0.stop() }
        timers.forEach { $0.cancel() }
        for writer in writers.values {
            if writer.frames > 0 {
                do { try writer.append([], endingAt: Int(end * Double(WavWriter.sampleRate)), realign: true) } catch { log("\(error)") }
            }
            do { try writer.close() } catch { log("\(error)") }
        }
        info?.duration = round2(end)
        saveInfo()
        if let error { fatal(error) }
        emit(["event": "stopped", "dir": dir.path, "duration": info?.duration ?? 0])
        exit(0)
    }

    private func saveInfo() {
        do { try info?.write(to: dir.appendingPathComponent("recording.json")) } catch { log("recording.json 저장 실패: \(error)") }
    }

    private func every(_ interval: Double, _ handler: @escaping () -> Void) {
        let timer = DispatchSource.makeTimerSource(queue: q)
        timer.schedule(deadline: .now() + interval, repeating: interval)
        timer.setEventHandler(handler: handler)
        timer.resume()
        timers.append(timer)
    }
}

extension Track {
    var file: String { "\(rawValue).wav" }
}

// Quirk: FileHandle은 EPIPE에서 예외로 죽는다.
func emit(_ object: [String: Any]) {
    guard var data = try? jsonData(object) else {
        log("이벤트 직렬화 실패: \(object)")
        return
    }
    data.append(0x0A)
    data.withUnsafeBytes { _ = write(STDOUT_FILENO, $0.baseAddress, $0.count) }
}

func warning(_ code: String, _ message: String) {
    emit(["event": "warning", "code": code, "message": message])
}

func fatal(_ message: String) -> Never {
    emit(["event": "error", "message": message])
    exit(1)
}

func log(_ message: String) {
    fputs("tractus-rec: \(message)\n", stderr)
}
