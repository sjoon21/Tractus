import AVFoundation
import CoreAudio
import Foundation
import ObjCCatch
import RecorderKit

typealias SampleSink = ([Int16]) -> Void

protocol AudioSource: AnyObject {
    func start(_ sink: @escaping SampleSink) throws
    func stop()
}

final class MonoConverter {
    static let outFormat = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: Double(WavWriter.sampleRate), channels: 1, interleaved: true)!
    private let converter: AVAudioConverter

    // Quirk: 음성 처리를 켠 입력은 여러 채널로 나오고 처리된 소리는 첫 채널에만 있다.
    init?(from format: AVAudioFormat, firstChannelOnly: Bool = false) {
        guard let c = AVAudioConverter(from: format, to: Self.outFormat) else { return nil }
        c.downmix = true
        if firstChannelOnly, format.channelCount > 1 { c.channelMap = [0] }
        converter = c
    }

    func convert(_ buffer: AVAudioPCMBuffer) -> [Int16] {
        let capacity = AVAudioFrameCount(Double(buffer.frameLength) * Self.outFormat.sampleRate / buffer.format.sampleRate) + 64
        guard buffer.frameLength > 0, let out = AVAudioPCMBuffer(pcmFormat: Self.outFormat, frameCapacity: capacity) else { return [] }
        var fed = false
        var error: NSError?
        let status = converter.convert(to: out, error: &error) { _, inputStatus in
            if fed { inputStatus.pointee = .noDataNow; return nil }
            fed = true
            inputStatus.pointee = .haveData
            return buffer
        }
        guard status != .error, let p = out.int16ChannelData else {
            log("변환 실패: \(error?.localizedDescription ?? "알 수 없음")")
            return []
        }
        return Array(UnsafeBufferPointer(start: p[0], count: Int(out.frameLength)))
    }
}

// Quirk: 입력 장치가 바뀌면 AVAudioEngine이 스스로 멈춘다.
final class MicSource: AudioSource {
    // Quirk: 장치가 바뀌면 같은 엔진의 입력 노드가 낡은 포맷을 쥔 채 남는다.
    private var engine = AVAudioEngine()
    private var observer: NSObjectProtocol?
    private let onChange: () -> Void
    private(set) var echoCancel: Bool

    init(echoCancel: Bool, onChange: @escaping () -> Void) {
        self.echoCancel = echoCancel
        self.onChange = onChange
        if echoCancel { try? enableVoiceProcessing() }
        attach()
    }

    private func attach() {
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil) { [onChange] _ in onChange() }
    }

    // Quirk: 덕킹 설정을 바꿔도 구성 변경 알림이 온다.
    private func enableVoiceProcessing() throws {
        let input = engine.inputNode
        try input.setVoiceProcessingEnabled(true)
        input.voiceProcessingOtherAudioDuckingConfiguration = AVAudioVoiceProcessingOtherAudioDuckingConfiguration(enableAdvancedDucking: false, duckingLevel: .min)
    }

    func start(_ sink: @escaping SampleSink) throws {
        if echoCancel {
            do {
                if !engine.inputNode.isVoiceProcessingEnabled { try enableVoiceProcessing() }
                try open(sink)
            } catch {
                stop()
                try? engine.inputNode.setVoiceProcessingEnabled(false)
                try open(sink)
                echoCancel = false
                warning("echo_cancel_failed", "에코 제거를 켜지 못해 에코 제거 없이 녹음합니다: \(error)")
            }
            return
        }
        try open(sink)
    }

    private func open(_ sink: @escaping SampleSink) throws {
        let input = engine.inputNode
        if let rate = micClientRateToSet(clientRate: input.outputFormat(forBus: 0).sampleRate, hardwareRate: input.inputFormat(forBus: 0).sampleRate, voiceProcessing: input.isVoiceProcessingEnabled),
           let unit = input.audioUnit {
            followHardwareRate(unit, rate)
        }
        let format = input.outputFormat(forBus: 0)
        let hardware = input.inputFormat(forBus: 0)
        if let problem = micFormatProblem(tapRate: format.sampleRate, tapChannels: Int(format.channelCount), hardwareRate: hardware.sampleRate, hardwareChannels: Int(hardware.channelCount), voiceProcessing: input.isVoiceProcessingEnabled) {
            throw WavError.io(problem)
        }
        guard let converter = MonoConverter(from: format, firstChannelOnly: input.isVoiceProcessingEnabled) else {
            throw WavError.io("입력 장치가 없거나 포맷을 변환할 수 없습니다 (\(format))")
        }
        do {
            // Quirk: AVFAudio는 Swift가 잡지 못하는 NSException을 던질 수 있다.
            try TractusObjC.catching { input.installTap(onBus: 0, bufferSize: 4800, format: format) { buffer, _ in sink(converter.convert(buffer)) } }
        } catch {
            throw WavError.io("마이크 입력을 열지 못했습니다: \(error.localizedDescription)")
        }
        do {
            try engine.start()
        } catch {
            input.removeTap(onBus: 0)
            throw error
        }
    }

    // Source: Yogurt (FrigadeHQ/yogurt, MIT)
    private func followHardwareRate(_ unit: AudioUnit, _ rate: Double) {
        var client = AudioStreamBasicDescription()
        var size = UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
        guard AudioUnitGetProperty(unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Output, 1, &client, &size) == noErr else { return }
        log("마이크가 \(Int(rate))Hz로 돌아 입력 표본 속도를 \(Int(client.mSampleRate))Hz에서 맞춥니다")
        client.mSampleRate = rate
        let status = AudioUnitSetProperty(unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Output, 1, &client, size)
        if status != noErr { log("마이크 입력 표본 속도를 바꾸지 못했습니다 (OSStatus \(status))") }
    }

    func stop() {
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        engine = AVAudioEngine()
        attach()
    }
}

// Source: AudioCap (insidegui/AudioCap, BSD-2-Clause) ProcessTap.swift
// Quirk: aggregate device는 시작할 때의 기본 출력 장치에 묶인다.
final class SystemTap: AudioSource {
    private var tapID = AudioObjectID(kAudioObjectUnknown)
    private var aggregateID = AudioObjectID(kAudioObjectUnknown)
    private var procID: AudioDeviceIOProcID?
    private let queue = DispatchQueue(label: "tractus.rec.tap")
    private let onChange: (() -> Void)?
    private var listeners: [(AudioObjectID, AudioObjectPropertyAddress, AudioObjectPropertyListenerBlock)] = []

    init(onChange: (() -> Void)? = nil) {
        self.onChange = onChange
        guard let onChange else { return }
        var address = propertyAddress(kAudioHardwarePropertyDefaultSystemOutputDevice)
        let status = AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &address, queue) { _, _ in onChange() }
        if status != noErr { log("기본 출력 장치 리스너 등록 실패 (OSStatus \(status))") }
    }

    func start(_ sink: @escaping SampleSink) throws {
        do {
            let description = CATapDescription(monoGlobalTapButExcludeProcesses: ownProcessObject().map { [$0] } ?? [])
            description.uuid = UUID()
            description.isPrivate = true
            description.muteBehavior = .unmuted
            try check(AudioHardwareCreateProcessTap(description, &tapID), "AudioHardwareCreateProcessTap")

            var asbd = AudioStreamBasicDescription()
            try getProperty(tapID, kAudioTapPropertyFormat, &asbd)
            let tapRate = asbd.mSampleRate

            var outputDevice = AudioObjectID(kAudioObjectUnknown)
            try getProperty(AudioObjectID(kAudioObjectSystemObject), kAudioHardwarePropertyDefaultSystemOutputDevice, &outputDevice)
            var uid: Unmanaged<CFString>?
            try getProperty(outputDevice, kAudioDevicePropertyDeviceUID, &uid)
            guard let outputUID = uid?.takeRetainedValue() as String? else { throw WavError.io("출력 장치 UID를 읽지 못했습니다") }

            let aggregate: [String: Any] = [
                kAudioAggregateDeviceNameKey: "Tractus-Tap",
                kAudioAggregateDeviceUIDKey: UUID().uuidString,
                kAudioAggregateDeviceMainSubDeviceKey: outputUID,
                kAudioAggregateDeviceIsPrivateKey: true,
                kAudioAggregateDeviceIsStackedKey: false,
                kAudioAggregateDeviceTapAutoStartKey: true,
                kAudioAggregateDeviceSubDeviceListKey: [[kAudioSubDeviceUIDKey: outputUID]],
                kAudioAggregateDeviceTapListKey: [[kAudioSubTapDriftCompensationKey: true, kAudioSubTapUIDKey: description.uuid.uuidString]],
            ]
            try check(AudioHardwareCreateAggregateDevice(aggregate as CFDictionary, &aggregateID), "AudioHardwareCreateAggregateDevice")

            let deviceRate = { [aggregateID] () -> Double? in
                var rate = Float64(0)
                return (try? getProperty(aggregateID, kAudioDevicePropertyNominalSampleRate, &rate)) != nil && rate > 0 ? rate : nil
            }
            asbd.mSampleRate = systemTapRate(tapRate: tapRate, deviceRate: deviceRate())
            if asbd.mSampleRate != tapRate { log("tap은 \(Int(tapRate))Hz라고 하지만 장치는 \(Int(asbd.mSampleRate))Hz로 돕니다") }
            guard let format = AVAudioFormat(streamDescription: &asbd), let converter = MonoConverter(from: format) else {
                throw WavError.io("tap 포맷을 변환할 수 없습니다")
            }
            watchRate(aggregateID, kAudioDevicePropertyNominalSampleRate, from: asbd.mSampleRate, read: deviceRate)
            let tapFormatRate = { [tapID] () -> Double? in
                var d = AudioStreamBasicDescription()
                return (try? getProperty(tapID, kAudioTapPropertyFormat, &d)) != nil && d.mSampleRate > 0 ? d.mSampleRate : nil
            }
            // Quirk: tap 포맷은 장치에 붙으며 바뀔 수 있어 aggregate를 만든 뒤에 다시 읽어야 한다.
            watchRate(tapID, kAudioTapPropertyFormat, from: tapFormatRate() ?? tapRate, read: tapFormatRate)

            let channels = Int(format.channelCount)
            try check(AudioDeviceCreateIOProcIDWithBlock(&procID, aggregateID, queue) { _, input, _, _, _ in
                let list = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: input))
                guard let i = tapBufferIndex(channels: list.map { Int($0.mNumberChannels) }, tapChannels: channels) else { return }
                var one = AudioBufferList(mNumberBuffers: 1, mBuffers: list[i])
                withUnsafeMutablePointer(to: &one) { one in
                    guard let buffer = AVAudioPCMBuffer(pcmFormat: format, bufferListNoCopy: one, deallocator: nil) else { return }
                    // Quirk: IOProc의 input은 콜백 안에서만 유효하다.
                    sink(converter.convert(buffer))
                }
            }, "AudioDeviceCreateIOProcIDWithBlock")
            try check(AudioDeviceStart(aggregateID, procID), "AudioDeviceStart")
        } catch {
            stop()
            throw error
        }
    }

    private func watchRate(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector, from rate: Double, read: @escaping () -> Double?) {
        guard let onChange else { return }
        var address = propertyAddress(selector)
        let block: AudioObjectPropertyListenerBlock = { _, _ in
            guard let now = read(), now != rate else { return }
            log("시스템 오디오 표본 속도가 \(Int(rate))Hz에서 \(Int(now))Hz로 바뀌었습니다")
            onChange()
        }
        let status = AudioObjectAddPropertyListenerBlock(object, &address, queue, block)
        if status == noErr { listeners.append((object, address, block)) } else { log("표본 속도 리스너 등록 실패 (OSStatus \(status))") }
    }

    func stop() {
        for (object, address, block) in listeners {
            var address = address
            AudioObjectRemovePropertyListenerBlock(object, &address, queue, block)
        }
        listeners = []
        if aggregateID != kAudioObjectUnknown {
            if let procID {
                AudioDeviceStop(aggregateID, procID)
                AudioDeviceDestroyIOProcID(aggregateID, procID)
            }
            AudioHardwareDestroyAggregateDevice(aggregateID)
        }
        if tapID != kAudioObjectUnknown { AudioHardwareDestroyProcessTap(tapID) }
        procID = nil
        aggregateID = AudioObjectID(kAudioObjectUnknown)
        tapID = AudioObjectID(kAudioObjectUnknown)
    }

    private func ownProcessObject() -> AudioObjectID? {
        var pid = getpid()
        var object = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        var address = propertyAddress(kAudioHardwarePropertyTranslatePIDToProcessObject)
        let status = AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, UInt32(MemoryLayout<pid_t>.size), &pid, &size, &object)
        return status == noErr && object != kAudioObjectUnknown ? object : nil
    }
}

final class FakeSource {
    static let amplitude = 0.3
    let frequency: Double
    let gaps: Bool
    var index = 0

    init(frequency: Double, gaps: Bool) { self.frequency = frequency; self.gaps = gaps }

    func generate(upTo elapsed: Double) -> [Int16] {
        let target = Int(elapsed * Double(WavWriter.sampleRate))
        guard target > index else { return [] }
        let rate = Double(WavWriter.sampleRate)
        let out = (index..<target).map { i -> Int16 in
            let t = Double(i) / rate
            if gaps, t.truncatingRemainder(dividingBy: 2) >= 1, t.truncatingRemainder(dividingBy: 2) < 1.5 { return 0 }
            return Int16(Self.amplitude * 32767 * sin(2 * .pi * frequency * t))
        }
        index = target
        return out
    }
}

final class FlakyFakeMic: AudioSource {
    private let until: Double
    private let queue: DispatchQueue
    private let clock: () -> Double
    private var timer: DispatchSourceTimer?

    init(until: Double, queue: DispatchQueue, clock: @escaping () -> Double) { self.until = until; self.queue = queue; self.clock = clock }

    func start(_ sink: @escaping SampleSink) throws {
        guard clock() >= until else { throw WavError.io("시험: 마이크가 아직 준비되지 않았습니다") }
        let source = FakeSource(frequency: 440, gaps: false)
        source.index = Int(clock() * Double(WavWriter.sampleRate))
        let t = DispatchSource.makeTimerSource(queue: queue)
        t.schedule(deadline: .now(), repeating: 0.02)
        t.setEventHandler { [clock] in sink(source.generate(upTo: clock())) }
        t.resume()
        timer = t
    }

    func stop() {
        timer?.cancel()
        timer = nil
    }
}

func propertyAddress(_ selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
}

func getProperty<T>(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector, _ value: inout T) throws {
    var address = propertyAddress(selector)
    var size = UInt32(MemoryLayout<T>.size)
    let status = withUnsafeMutablePointer(to: &value) { AudioObjectGetPropertyData(object, &address, 0, nil, &size, $0) }
    try check(status, "AudioObjectGetPropertyData(\(selector))")
}

func check(_ status: OSStatus, _ what: String) throws {
    guard status == noErr else { throw WavError.io("\(what) 실패 (OSStatus \(status))") }
}
