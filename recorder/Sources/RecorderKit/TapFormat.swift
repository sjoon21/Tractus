// Quirk: 블루투스 헤드셋이 핸즈프리로 바뀌면 장치는 16 kHz로 도는데 tap은 48 kHz라고 보고한다.
public func systemTapRate(tapRate: Double, deviceRate: Double?) -> Double {
    if let deviceRate, deviceRate > 0 { return deviceRate }
    return tapRate
}

// Quirk: 출력 장치에 입력 스트림(헤드셋 마이크)이 있으면 그 버퍼가 앞에 오고 tap은 맨 뒤에 온다.
public func tapBufferIndex(channels: [Int], tapChannels: Int) -> Int? {
    channels.lastIndex(of: tapChannels)
}
