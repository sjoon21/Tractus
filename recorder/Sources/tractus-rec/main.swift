import AVFoundation
import Foundation
import RecorderKit

let usage = """
사용법:
  tractus-rec record --out <dir> [--no-mic] [--no-system] [--echo-cancel] [--fake]
  tractus-rec check
  tractus-rec mic-permission [--request]
  tractus-rec mic-apps
  tractus-rec calendar access|request|list|next [--ahead 분] [--exclude 캘린더ID]…
  tractus-rec calendar range --from YYYY-MM-DD [--days N] [--exclude 캘린더ID]…
"""

signal(SIGPIPE, SIG_IGN)

func micAllowed() -> Bool {
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized: return true
    case .notDetermined:
        let done = DispatchSemaphore(value: 0)
        var granted = false
        AVCaptureDevice.requestAccess(for: .audio) { granted = $0; done.signal() }
        done.wait()
        return granted
    default: return false
    }
}

func runRecord(_ args: [String]) -> Never {
    let options: RecordOptions
    do { options = try RecordOptions.parse(args) } catch { fatal("\(error)\n\(usage)") }
    var tracks: [Track] = (options.mic ? [.mic] : []) + (options.system ? [.system] : [])
    if tracks.contains(.mic), !options.fake, !micAllowed() {
        warning("mic_denied", "마이크 권한이 없습니다")
        tracks.removeAll { $0 == .mic }
    }

    let recorder = Recorder(dir: URL(fileURLWithPath: options.out).standardizedFileURL, fake: options.fake, echoCancel: options.echoCancel && !options.fake)
    recorder.start(tracks)
    let awake = options.fake ? nil : ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .idleSystemSleepDisabled], reason: "Tractus is recording")

    let signalSources = [SIGINT, SIGTERM].map { sig -> DispatchSourceSignal in
        signal(sig, SIG_IGN)
        let source = DispatchSource.makeSignalSource(signal: sig, queue: recorder.q)
        source.setEventHandler { recorder.stop() }
        source.resume()
        return source
    }
    Thread.detachNewThread {
        while let line = readLine() { recorder.q.async { recorder.handle(line) } }
        recorder.q.async { recorder.stop() }
    }
    withExtendedLifetime((signalSources, awake)) { dispatchMain() }
}

func runCheck() -> Never {
    let mic: String
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized: mic = "granted"
    case .notDetermined: mic = "undetermined"
    default: mic = "denied"
    }

    var system = "error"
    let lock = NSLock()
    var nonzero = false
    let tap = SystemTap()
    do {
        try tap.start { samples in
            if samples.contains(where: { $0 != 0 }) { lock.withLock { nonzero = true } }
        }
        Thread.sleep(forTimeInterval: 1)
        tap.stop()
        system = lock.withLock { nonzero } ? "ok" : "zero"
    } catch {
        log("\(error)")
    }

    let v = ProcessInfo.processInfo.operatingSystemVersion
    let macos = "\(v.majorVersion).\(v.minorVersion)" + (v.patchVersion > 0 ? ".\(v.patchVersion)" : "")
    emit(["mic": mic, "system": system, "macos": macos])
    exit(0)
}

func runMicPermission(_ args: [String]) -> Never {
    if args.contains("--request"), AVCaptureDevice.authorizationStatus(for: .audio) == .notDetermined { _ = micAllowed() }
    let mic: String
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized: mic = "granted"
    case .notDetermined: mic = "undetermined"
    default: mic = "denied"
    }
    emit(["mic": mic])
    exit(0)
}

let args = Array(CommandLine.arguments.dropFirst())
switch args.first {
case "record": runRecord(Array(args.dropFirst()))
case "check": runCheck()
case "mic-permission": runMicPermission(Array(args.dropFirst()))
case "mic-apps": runMicApps()
case "calendar": runCalendar(Array(args.dropFirst()))
default:
    fputs(usage + "\n", stderr)
    exit(args.isEmpty || args.first == "--help" || args.first == "-h" ? 0 : 1)
}
