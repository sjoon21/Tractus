import AppKit
import CoreAudio
import RecorderKit

// Source: Yogurt (FrigadeHQ/yogurt, MIT) native/yogurt-mac/main.swift

private func address(_ selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
}

private func processObjects() -> [AudioObjectID] {
    var a = address(kAudioHardwarePropertyProcessObjectList)
    var size: UInt32 = 0
    let sys = AudioObjectID(kAudioObjectSystemObject)
    guard AudioObjectGetPropertyDataSize(sys, &a, 0, nil, &size) == noErr, size > 0 else { return [] }
    var ids = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
    guard AudioObjectGetPropertyData(sys, &a, 0, nil, &size, &ids) == noErr else { return [] }
    return ids
}

private func uint(_ obj: AudioObjectID, _ sel: AudioObjectPropertySelector) -> UInt32 {
    var a = address(sel), v: UInt32 = 0, size = UInt32(MemoryLayout<UInt32>.size)
    _ = AudioObjectGetPropertyData(obj, &a, 0, nil, &size, &v)
    return v
}

private func bundleID(_ obj: AudioObjectID) -> String {
    var a = address(kAudioProcessPropertyBundleID), size = UInt32(MemoryLayout<CFString?>.size)
    var s: Unmanaged<CFString>?
    guard AudioObjectGetPropertyData(obj, &a, 0, nil, &size, &s) == noErr, let v = s else { return "" }
    return v.takeRetainedValue() as String
}

func runMicApps() -> Never {
    let me = ProcessInfo.processInfo.processIdentifier
    let mic: [[String: Any]] = processObjects().compactMap { obj in
        guard uint(obj, kAudioProcessPropertyIsRunningInput) != 0 else { return nil }
        let pid = Int32(bitPattern: uint(obj, kAudioProcessPropertyPID))
        guard pid != me else { return nil }
        return ["bundle_id": bundleID(obj), "pid": Int(pid)]
    }
    let running = NSWorkspace.shared.runningApplications.filter { $0.activationPolicy == .regular }.compactMap(\.bundleIdentifier)
    emit(["mic": mic, "running": Array(Set(running)).sorted(), "now": isoLocal(Date())])
    exit(0)
}
