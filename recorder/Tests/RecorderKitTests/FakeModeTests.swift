import Foundation
import XCTest

final class FakeModeTests: XCTestCase {
    var binary: URL { Bundle(for: Self.self).bundleURL.deletingLastPathComponent().appendingPathComponent("tractus-rec") }

    struct Run { let events: [[String: Any]]; let status: Int32; let dir: URL }

    func run(_ extra: [String], env: [String: String] = [:], _ drive: (Process, FileHandle) throws -> Void) throws -> Run {
        let dir = try tempDir().appendingPathComponent("rec")
        let p = Process()
        p.executableURL = binary
        p.arguments = ["record", "--out", dir.path, "--fake"] + extra
        p.environment = ProcessInfo.processInfo.environment.merging(env) { _, new in new }
        let stdin = Pipe(), stdout = Pipe()
        p.standardInput = stdin
        p.standardOutput = stdout
        let exited = DispatchSemaphore(value: 0)
        p.terminationHandler = { _ in exited.signal() }
        try p.run()
        try drive(p, stdin.fileHandleForWriting)
        if exited.wait(timeout: .now() + 10) == .timedOut {
            p.interrupt(); kill(p.processIdentifier, SIGKILL)
            XCTFail("10초 안에 끝나지 않음")
        }
        let out = stdout.fileHandleForReading.readDataToEndOfFile()
        let events = String(decoding: out, as: UTF8.self).split(separator: "\n").map {
            (try? JSONSerialization.jsonObject(with: Data($0.utf8))) as? [String: Any] ?? ["invalid": String($0)]
        }
        return Run(events: events, status: p.terminationStatus, dir: dir)
    }

    func testFakeRecordingWithCommands() throws {
        let r = try run([]) { _, stdin in
            Thread.sleep(forTimeInterval: 0.8)
            stdin.write(Data("bookmark\nmemo 테스트\nunknown\n".utf8))
            Thread.sleep(forTimeInterval: 1.4)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(r.status, 0)
        XCTAssertFalse(r.events.contains { $0["invalid"] != nil }, "stdout은 JSON Lines만")

        let started = try XCTUnwrap(r.events.first)
        XCTAssertEqual(started["event"] as? String, "started")
        XCTAssertEqual(started["tracks"] as? [String], ["mic", "system"])
        XCTAssertEqual(started["sample_rate"] as? Int, 48_000)
        XCTAssertEqual(started["dir"] as? String, r.dir.path)
        XCTAssertEqual(started["echo_cancel"] as? Bool, false)

        let levels = r.events.filter { $0["event"] as? String == "level" }
        XCTAssertGreaterThanOrEqual(levels.count, 6, "250ms마다")
        let ts = levels.compactMap { $0["t"] as? Double }
        XCTAssertEqual(ts, ts.sorted())
        for l in levels { XCTAssertEqual(l["mic"] as? Double ?? 0, -13.5, accuracy: 0.5) }
        XCTAssertTrue(levels.contains { $0["system"] as? Double == -100 }, "시스템 트랙의 무음 구간(1.0~1.5초)")
        XCTAssertTrue(levels.contains { ($0["system"] as? Double ?? -100) > -20 })
        XCTAssertFalse(r.events.contains { $0["code"] as? String == "system_zero" }, "0.5초 무음은 system_zero가 아니다")

        let marks = r.events.filter { $0["event"] as? String == "mark" }
        XCTAssertEqual(marks.map { $0["kind"] as? String }, ["bookmark", "memo"])
        XCTAssertTrue(marks[0]["text"] is NSNull)
        XCTAssertEqual(marks[1]["text"] as? String, "테스트")

        let stopped = try XCTUnwrap(r.events.last)
        XCTAssertEqual(stopped["event"] as? String, "stopped")
        let duration = try XCTUnwrap(stopped["duration"] as? Double)
        XCTAssertEqual(duration - (marks[0]["t"] as? Double ?? 0), 1.4, accuracy: 0.2)

        for name in ["mic.wav", "system.wav"] {
            let h = try WavHeader(r.dir.appendingPathComponent(name))
            XCTAssertEqual(h.sampleRate, 48_000)
            XCTAssertEqual(h.channels, 1)
            XCTAssertEqual(h.bits, 16)
            XCTAssertEqual(Int(h.dataBytes), h.fileBytes - 44, "\(name) 종료 시 헤더 확정")
            XCTAssertEqual(Double(h.dataBytes) / 96_000, duration, accuracy: 0.05, name)
        }

        let info = try JSONSerialization.jsonObject(with: Data(contentsOf: r.dir.appendingPathComponent("recording.json"))) as! [String: Any]
        XCTAssertEqual(info["schema_version"] as? Int, 1)
        XCTAssertEqual(info["started_at"] as? String, started["started_at"] as? String)
        XCTAssertEqual(info["duration"] as? Double, duration)
        XCTAssertEqual(info["tracks"] as? [String: String], ["mic": "mic.wav", "system": "system.wav"])
        XCTAssertEqual(info["echo_cancel"] as? Bool, false)
        let saved = info["marks"] as! [[String: Any]]
        XCTAssertEqual(saved.count, 2)
        XCTAssertEqual(saved[1]["text"] as? String, "테스트")
    }

    func testMarksCanBeEditedAndDeletedWhileRecording() throws {
        let r = try run([]) { _, stdin in
            Thread.sleep(forTimeInterval: 0.6)
            stdin.write(Data("memo 첫 메모\nbookmark\nmemo 셋째\n".utf8))
            Thread.sleep(forTimeInterval: 0.3)
            stdin.write(Data("mark_edit 0 고친 메모\nmark_edit 1 북마크에 글\nmark_delete 2\nmark_delete 9\n".utf8))
            Thread.sleep(forTimeInterval: 0.3)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(r.status, 0)
        let lists = r.events.filter { $0["event"] as? String == "marks" }.map { ($0["marks"] as? [[String: Any]]) ?? [] }
        XCTAssertEqual(lists.count, 4, "명령마다 지금 목록을 알린다 (무시한 명령도)")
        XCTAssertEqual(lists[0].map { $0["text"] as? String }, ["고친 메모", nil, "셋째"])
        XCTAssertEqual(lists[1].map { $0["kind"] as? String }, ["memo", "bookmark", "memo"], "북마크는 글을 고치지 않는다")
        XCTAssertEqual(lists[2].map { $0["text"] as? String }, ["고친 메모", nil])
        XCTAssertEqual(lists[3].count, 2, "없는 번호는 무시")
        let info = try JSONSerialization.jsonObject(with: Data(contentsOf: r.dir.appendingPathComponent("recording.json"))) as! [String: Any]
        let saved = info["marks"] as! [[String: Any]]
        XCTAssertEqual(saved.map { $0["text"] as? String }, ["고친 메모", nil])
    }

    func testSigtermStopsGracefully() throws {
        let r = try run(["--no-mic"]) { p, _ in
            Thread.sleep(forTimeInterval: 0.7)
            p.terminate()
        }
        XCTAssertEqual(r.status, 0)
        XCTAssertEqual(r.events.first?["tracks"] as? [String], ["system"])
        XCTAssertTrue(r.events.contains { $0["event"] as? String == "level" && $0["mic"] is NSNull }, "없는 트랙은 null")
        XCTAssertEqual(r.events.last?["event"] as? String, "stopped")
        XCTAssertFalse(FileManager.default.fileExists(atPath: r.dir.appendingPathComponent("mic.wav").path))
        let h = try WavHeader(r.dir.appendingPathComponent("system.wav"))
        XCTAssertEqual(Int(h.dataBytes), h.fileBytes - 44)
        let info = try JSONSerialization.jsonObject(with: Data(contentsOf: r.dir.appendingPathComponent("recording.json"))) as! [String: Any]
        XCTAssertEqual(info["tracks"] as? [String: String], ["system": "system.wav"])
        XCTAssertNotNil(info["duration"] as? Double)
    }

    func testFakeIgnoresEchoCancel() throws {
        let r = try run(["--echo-cancel"]) { _, stdin in
            Thread.sleep(forTimeInterval: 0.6)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(r.status, 0)
        let started = try XCTUnwrap(r.events.first)
        XCTAssertEqual(started["event"] as? String, "started")
        XCTAssertEqual(started["echo_cancel"] as? Bool, false)
        XCTAssertFalse(r.events.contains { $0["event"] as? String == "warning" })
        XCTAssertEqual(r.events.last?["event"] as? String, "stopped")
        let info = try JSONSerialization.jsonObject(with: Data(contentsOf: r.dir.appendingPathComponent("recording.json"))) as! [String: Any]
        XCTAssertEqual(info["echo_cancel"] as? Bool, false)
    }

    func testStdinEOFStopsGracefully() throws {
        let r = try run([]) { _, stdin in
            Thread.sleep(forTimeInterval: 0.6)
            try stdin.close()
        }
        XCTAssertEqual(r.status, 0)
        XCTAssertEqual(r.events.last?["event"] as? String, "stopped")
        let h = try WavHeader(r.dir.appendingPathComponent("mic.wav"))
        XCTAssertEqual(Int(h.dataBytes), h.fileBytes - 44)
    }

    func events(_ r: Run, _ name: String) -> [[String: Any]] { r.events.filter { $0["event"] as? String == name } }

    func info(_ r: Run) throws -> [String: Any] {
        try JSONSerialization.jsonObject(with: Data(contentsOf: r.dir.appendingPathComponent("recording.json"))) as! [String: Any]
    }

    func seconds(_ name: String, in r: Run) throws -> Double {
        let h = try WavHeader(r.dir.appendingPathComponent(name))
        XCTAssertEqual(Int(h.dataBytes), h.fileBytes - 44, "\(name) 종료 시 헤더 확정")
        return Double(h.dataBytes) / 96_000
    }

    func longestZeroRun(_ url: URL) throws -> Int {
        let d = try Data(contentsOf: url).dropFirst(44)
        var longest = 0, run = 0
        d.withUnsafeBytes { raw in
            for s in raw.bindMemory(to: Int16.self) {
                run = s == 0 ? run + 1 : 0
                longest = max(longest, run)
            }
        }
        return longest
    }

    func testPauseExcludesPausedTimeFromTimeline() throws {
        let r = try run([]) { _, stdin in
            Thread.sleep(forTimeInterval: 0.7)
            stdin.write(Data("pause\n".utf8))
            Thread.sleep(forTimeInterval: 0.3)
            stdin.write(Data("bookmark\nmemo 정지 중 메모\n".utf8))
            Thread.sleep(forTimeInterval: 1.2)
            stdin.write(Data("resume\n".utf8))
            Thread.sleep(forTimeInterval: 0.7)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(r.status, 0)
        XCTAssertFalse(r.events.contains { $0["invalid"] != nil })

        let paused = try XCTUnwrap(events(r, "paused").first)
        let resumed = try XCTUnwrap(events(r, "resumed").first)
        XCTAssertEqual(events(r, "paused").count, 1)
        XCTAssertEqual(events(r, "resumed").count, 1)
        let p = try XCTUnwrap(paused["elapsed"] as? Double)
        XCTAssertEqual(resumed["elapsed"] as? Double ?? -1, p, accuracy: 0.03, "계속 시각 = 멈춘 오디오 시각")

        let pi = try XCTUnwrap(r.events.firstIndex { $0["event"] as? String == "paused" })
        let ri = try XCTUnwrap(r.events.firstIndex { $0["event"] as? String == "resumed" })
        XCTAssertFalse(r.events[pi..<ri].contains { $0["event"] as? String == "level" }, "일시정지 중 level 없음")
        let after = r.events[ri...].filter { $0["event"] as? String == "level" }.compactMap { $0["t"] as? Double }
        XCTAssertFalse(after.isEmpty)
        XCTAssertGreaterThanOrEqual(after.first!, p - 0.01)
        XCTAssertLessThan(after.first!, p + 0.5, "벽시계(1.2초 점프)가 아니라 오디오 시계")

        let marks = events(r, "mark")
        XCTAssertEqual(marks.map { $0["kind"] as? String }, ["bookmark", "memo"])
        for m in marks { XCTAssertEqual(m["t"] as? Double ?? -1, p, accuracy: 0.011) }

        let stopped = try XCTUnwrap(r.events.last)
        let duration = try XCTUnwrap(stopped["duration"] as? Double)
        XCTAssertEqual(duration, p + 0.7, accuracy: 0.25, "duration은 일시정지(1.5초)를 뺀 오디오 시계")
        XCTAssertLessThan(duration, p + 1.2, "일시정지 시간이 들어가지 않는다")

        let mic = try seconds("mic.wav", in: r), system = try seconds("system.wav", in: r)
        XCTAssertEqual(mic, duration, accuracy: 0.05)
        XCTAssertEqual(system, duration, accuracy: 0.05)
        XCTAssertEqual(mic, system, accuracy: 0.03, "트랙 정렬")
        XCTAssertLessThan(try longestZeroRun(r.dir.appendingPathComponent("mic.wav")), 4_800)

        let json = try info(r)
        XCTAssertEqual(json["duration"] as? Double, duration)
        let pauses = try XCTUnwrap(json["pauses"] as? [[String: Any]])
        XCTAssertEqual(pauses.count, 1)
        XCTAssertEqual(pauses[0]["at"] as? Double ?? -1, p, accuracy: 0.011)
        let f = ISO8601DateFormatter()
        let start = try XCTUnwrap(f.date(from: pauses[0]["wall_start"] as? String ?? ""))
        let end = try XCTUnwrap(f.date(from: pauses[0]["wall_end"] as? String ?? ""))
        XCTAssertEqual(end.timeIntervalSince(start), 1.5, accuracy: 0.9, "ISO는 초 단위라 오차를 넉넉히")
        let saved = json["marks"] as! [[String: Any]]
        XCTAssertEqual(saved.count, 2)
    }

    func testRedundantPauseAndResumeAreIgnored() throws {
        let r = try run(["--no-system"]) { _, stdin in
            Thread.sleep(forTimeInterval: 0.4)
            stdin.write(Data("resume\n".utf8))
            Thread.sleep(forTimeInterval: 0.2)
            stdin.write(Data("pause\n".utf8))
            Thread.sleep(forTimeInterval: 0.2)
            stdin.write(Data("pause\n".utf8))
            Thread.sleep(forTimeInterval: 0.3)
            stdin.write(Data("resume\nresume\n".utf8))
            Thread.sleep(forTimeInterval: 0.3)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(r.status, 0)
        XCTAssertEqual(events(r, "paused").count, 1)
        XCTAssertEqual(events(r, "resumed").count, 1)
        XCTAssertFalse(r.events.contains { $0["event"] as? String == "warning" || $0["event"] as? String == "error" })
        XCTAssertEqual(((try info(r))["pauses"] as? [[String: Any]])?.count, 1)
    }

    func testStopWhilePausedFlushesAndClosesPause() throws {
        let r = try run(["--no-system"]) { _, stdin in
            Thread.sleep(forTimeInterval: 0.7)
            stdin.write(Data("pause\n".utf8))
            Thread.sleep(forTimeInterval: 0.6)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(r.status, 0)
        let p = try XCTUnwrap(events(r, "paused").first?["elapsed"] as? Double)
        XCTAssertTrue(events(r, "resumed").isEmpty)
        let stopped = try XCTUnwrap(r.events.last)
        XCTAssertEqual(stopped["event"] as? String, "stopped")
        XCTAssertEqual(stopped["duration"] as? Double ?? -1, p, accuracy: 0.03, "duration에 일시정지가 들어가지 않는다")
        XCTAssertEqual(try seconds("mic.wav", in: r), p, accuracy: 0.05)
        let json = try info(r)
        XCTAssertEqual(json["duration"] as? Double, stopped["duration"] as? Double)
        XCTAssertEqual((json["pauses"] as? [[String: Any]])?.count, 1, "열린 일시정지는 종료 때 닫는다")
    }

    func testSigtermWhilePausedFlushes() throws {
        let r = try run(["--no-system"]) { p, stdin in
            Thread.sleep(forTimeInterval: 0.7)
            stdin.write(Data("pause\n".utf8))
            Thread.sleep(forTimeInterval: 0.5)
            p.terminate()
        }
        XCTAssertEqual(r.status, 0)
        XCTAssertEqual(r.events.last?["event"] as? String, "stopped")
        let duration = try XCTUnwrap(r.events.last?["duration"] as? Double)
        XCTAssertEqual(try seconds("mic.wav", in: r), duration, accuracy: 0.05)
        XCTAssertEqual(((try info(r))["pauses"] as? [[String: Any]])?.count, 1)
    }

    func testPauseRightAfterStart() throws {
        let r = try run(["--no-system"]) { _, stdin in
            stdin.write(Data("pause\n".utf8))
            Thread.sleep(forTimeInterval: 0.8)
            stdin.write(Data("resume\n".utf8))
            Thread.sleep(forTimeInterval: 0.7)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(r.status, 0)
        let p = try XCTUnwrap(events(r, "paused").first?["elapsed"] as? Double)
        XCTAssertLessThan(p, 0.3)
        let duration = try XCTUnwrap(r.events.last?["duration"] as? Double)
        XCTAssertEqual(duration, p + 0.7, accuracy: 0.25)
        XCTAssertEqual(try seconds("mic.wav", in: r), duration, accuracy: 0.05)
        XCTAssertLessThan(try longestZeroRun(r.dir.appendingPathComponent("mic.wav")), 100)
    }

    func testMuteSilencesOnlyTheMicAndSurvivesPause() throws {
        let r = try run([]) { _, stdin in
            Thread.sleep(forTimeInterval: 0.6)
            stdin.write(Data("mute\n".utf8))
            Thread.sleep(forTimeInterval: 0.3)
            stdin.write(Data("pause\n".utf8))
            Thread.sleep(forTimeInterval: 0.3)
            stdin.write(Data("resume\n".utf8))
            Thread.sleep(forTimeInterval: 0.3)
            stdin.write(Data("mute\nunmute\nunmute\n".utf8))
            Thread.sleep(forTimeInterval: 0.5)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(r.status, 0)
        XCTAssertEqual(events(r, "muted").count, 1)
        XCTAssertEqual(events(r, "unmuted").count, 1)
        let m = try XCTUnwrap(events(r, "muted").first?["elapsed"] as? Double)
        let u = try XCTUnwrap(events(r, "unmuted").first?["elapsed"] as? Double)
        XCTAssertEqual(u - m, 0.6, accuracy: 0.2, "끈 구간은 오디오 시계(일시정지 0.3초는 빠진다)")

        let mi = try XCTUnwrap(r.events.firstIndex { $0["event"] as? String == "muted" })
        let ui = try XCTUnwrap(r.events.firstIndex { $0["event"] as? String == "unmuted" })
        let during = r.events[mi..<ui].filter { $0["event"] as? String == "level" }
        XCTAssertFalse(during.isEmpty)
        for l in during { XCTAssertEqual(l["mic"] as? Double, -100) }
        XCTAssertTrue(during.contains { ($0["system"] as? Double ?? -100) > -20 })
        let after = r.events[ui...].filter { $0["event"] as? String == "level" }.dropFirst()
        XCTAssertTrue(after.contains { ($0["mic"] as? Double ?? -100) > -20 }, "켜면 다시 들린다")

        let duration = try XCTUnwrap(r.events.last?["duration"] as? Double)
        XCTAssertEqual(try seconds("mic.wav", in: r), duration, accuracy: 0.05)
        XCTAssertEqual(try seconds("system.wav", in: r), duration, accuracy: 0.05)
        XCTAssertEqual(Double(try longestZeroRun(r.dir.appendingPathComponent("mic.wav"))) / 48_000, u - m, accuracy: 0.1)

        let json = try info(r)
        let mutes = try XCTUnwrap(json["mutes"] as? [[String: Any]])
        XCTAssertEqual(mutes.count, 1)
        XCTAssertEqual(mutes[0]["at"] as? Double, m)
        XCTAssertEqual(mutes[0]["until"] as? Double, u)
        XCTAssertEqual((json["pauses"] as? [[String: Any]])?.count, 1)
    }

    func testMuteClosesAtStopAndNeedsAMic() throws {
        let r = try run(["--no-system"]) { _, stdin in
            Thread.sleep(forTimeInterval: 0.4)
            stdin.write(Data("mute\n".utf8))
            Thread.sleep(forTimeInterval: 0.4)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(r.status, 0)
        let m = try XCTUnwrap(events(r, "muted").first?["elapsed"] as? Double)
        let duration = try XCTUnwrap(r.events.last?["duration"] as? Double)
        let mutes = try XCTUnwrap((try info(r))["mutes"] as? [[String: Any]])
        XCTAssertEqual(mutes.count, 1)
        XCTAssertEqual(mutes[0]["at"] as? Double, m)
        XCTAssertEqual(mutes[0]["until"] as? Double, duration)

        let n = try run(["--no-mic"]) { _, stdin in
            Thread.sleep(forTimeInterval: 0.3)
            stdin.write(Data("mute\n".utf8))
            Thread.sleep(forTimeInterval: 0.2)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(n.status, 0)
        XCTAssertTrue(events(n, "muted").isEmpty)
        XCTAssertEqual(((try info(n))["mutes"] as? [Any])?.count, 0)
    }

    func testMicThatFailsAtStartIsRetriedAndAligned() throws {
        let r = try run([], env: ["TRACTUS_REC_TEST_MIC_FAIL_UNTIL": "0.5"]) { _, stdin in
            Thread.sleep(forTimeInterval: 3.5)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(r.status, 0)
        XCTAssertEqual(events(r, "started").first?["tracks"] as? [String], ["mic", "system"], "마이크도 녹음 트랙이다")
        let warnings = events(r, "warning").compactMap { $0["code"] as? String }
        XCTAssertEqual(warnings, ["mic_failed", "mic_restarted"], "실패 경고는 한 번, 열리면 다시 연결 알림")
        XCTAssertTrue((events(r, "warning").first?["message"] as? String ?? "").contains("다시 연결을 시도합니다"))

        let duration = try XCTUnwrap(r.events.last?["duration"] as? Double)
        let mic = try seconds("mic.wav", in: r), system = try seconds("system.wav", in: r)
        XCTAssertEqual(system, duration, accuracy: 0.01)
        XCTAssertEqual(mic, duration, accuracy: 0.01, "트랙 정렬")
        let samples = try Data(contentsOf: r.dir.appendingPathComponent("mic.wav")).dropFirst(44).withUnsafeBytes { Array($0.bindMemory(to: Int16.self)) }
        let firstSound = try XCTUnwrap(samples.firstIndex { $0 != 0 })
        XCTAssertGreaterThan(Double(firstSound) / 48_000, 1.9)
        XCTAssertLessThan(Double(firstSound) / 48_000, duration - 0.5)
        XCTAssertLessThan(try longestZeroRun(r.dir.appendingPathComponent("mic.wav")), firstSound + 100, "열린 뒤에는 끊김이 없다")
        XCTAssertEqual(try info(r)["tracks"] as? [String: String], ["mic": "mic.wav", "system": "system.wav"])
    }

    func testMicThatNeverOpensStaysAnEmptyTrack() throws {
        let r = try run([], env: ["TRACTUS_REC_TEST_MIC_FAIL_UNTIL": "60"]) { _, stdin in
            Thread.sleep(forTimeInterval: 4.5)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(r.status, 0)
        XCTAssertEqual(events(r, "warning").compactMap { $0["code"] as? String }, ["mic_failed"])
        XCTAssertEqual(try FileManager.default.attributesOfItem(atPath: r.dir.appendingPathComponent("mic.wav").path)[.size] as? Int, 44)
        XCTAssertEqual(try info(r)["tracks"] as? [String: String], ["mic": "mic.wav", "system": "system.wav"])
    }

    func testMicOnlyRecordingStillFailsWhenMicFailsAtStart() throws {
        let r = try run(["--no-system"], env: ["TRACTUS_REC_TEST_MIC_FAIL_UNTIL": "60"]) { _, _ in }
        XCTAssertEqual(r.status, 1)
        XCTAssertEqual(events(r, "warning").compactMap { $0["code"] as? String }, ["mic_failed"])
        XCTAssertEqual(r.events.last?["event"] as? String, "error")
        XCTAssertFalse(FileManager.default.fileExists(atPath: r.dir.appendingPathComponent("mic.wav").path))
    }

    func testRecordingJsonHasEmptyPausesWhenNeverPaused() throws {
        let r = try run(["--no-system"]) { _, stdin in
            Thread.sleep(forTimeInterval: 0.4)
            stdin.write(Data("stop\n".utf8))
        }
        XCTAssertEqual(((try info(r))["pauses"] as? [Any])?.count, 0)
    }

    func testRefusesToOverwrite() throws {
        let dir = try tempDir()
        try Data().write(to: dir.appendingPathComponent("recording.json"))
        let p = Process()
        p.executableURL = binary
        p.arguments = ["record", "--out", dir.path, "--fake"]
        let out = Pipe()
        p.standardOutput = out
        try p.run()
        p.waitUntilExit()
        XCTAssertEqual(p.terminationStatus, 1)
        let line = String(decoding: out.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        XCTAssertTrue(line.contains(#""event":"error""#), line)
    }
}
