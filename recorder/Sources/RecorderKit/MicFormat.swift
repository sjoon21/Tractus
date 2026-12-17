// Quirk: 장치를 막 바꾼 뒤에는 채널 0이나 낡은 표본 속도가 남아 있고, 그때 installTap은 NSException을 던진다.
public func micFormatProblem(tapRate: Double, tapChannels: Int, hardwareRate: Double, hardwareChannels: Int, voiceProcessing: Bool) -> String? {
    if tapRate <= 0 || tapChannels <= 0 {
        return "입력 장치 포맷이 아직 준비되지 않았습니다 (\(Int(tapRate))Hz, \(tapChannels)채널)"
    }
    if hardwareRate <= 0 || hardwareChannels <= 0 {
        return "입력 장치가 아직 준비되지 않았습니다 (\(Int(hardwareRate))Hz, \(hardwareChannels)채널)"
    }
    if !voiceProcessing && tapRate != hardwareRate {
        return "입력 장치 포맷이 바뀌는 중입니다 (\(Int(tapRate))Hz ≠ \(Int(hardwareRate))Hz)"
    }
    return nil
}

// Quirk: 입력 유닛의 클라이언트 쪽은 이전 장치의 표본 속도를 기억해 속도가 다른 장치가 그대로는 열리지 않는다.
public func micClientRateToSet(clientRate: Double, hardwareRate: Double, voiceProcessing: Bool) -> Double? {
    !voiceProcessing && hardwareRate > 0 && clientRate != hardwareRate ? hardwareRate : nil
}
