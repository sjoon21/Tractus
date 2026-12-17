# 녹음 프로그램 `tractus-rec` 계약

> [데스크톱 앱 계약](../desktop.md) 1절이다. 절 번호는 그대로 쓴다.

## 1. 녹음 헬퍼 `tractus-rec` (recorder/, Swift)

Swift Package 실행 파일. 마이크는 AVAudioEngine, 시스템 오디오는 Core Audio process tap(macOS 14.4+, `AudioHardwareCreateProcessTap` + private aggregate device)으로 받는다. **트랙을 섞지 않고 따로 쓴다.**

### 녹음 모드 (2026-10-02 결정)

주 사용 사례는 **여러 명이 한 방에 모이는 대면 회의**다. 화상·하이브리드 회의는 보조다. 헤드폰을 전제하지 않는다.

| 모드 | 앱이 넘기는 인자 | 내용 |
| --- | --- | --- |
| **대면 녹음 (기본)** | `--no-system` | 마이크 하나로 방 안의 모든 사람을 녹음한다. 시스템 오디오가 없으니 에코 문제도 없다. 음성 처리(AGC·잡음 제거)를 켜지 않아 원음에 가깝게 녹음한다 |
| 화상·하이브리드 | `--echo-cancel` | 마이크 + 시스템 오디오. 스피커로 들어도 되도록 마이크 입력에 macOS 내장 에코 제거(AVAudioEngine voice processing)를 켜고, 다른 소리를 줄이는 ducking은 최소로 둔다 |

### `tractus-rec record --out <dir> [--no-mic] [--no-system] [--echo-cancel] [--fake]`

- `--echo-cancel`: 마이크 입력에 voice processing(에코 제거, AGC, 잡음 제거)을 켠다. 켜지 못하면 `warning`(`echo_cancel_failed`)을 내고 없이 녹음한다. `started` 이벤트와 `recording.json`에 `"echo_cancel": true|false`를 기록한다.

- `--fake`: 실제 장치 대신 생성한 신호(마이크 440 Hz, 시스템 660 Hz, 중간에 무음 구간)를 쓴다. 권한 없이 앱·테스트를 돌리는 개발용이다.

- `<dir>`을 만들고 다음을 쓴다.
  - `mic.wav`, `system.wav`: 48 kHz mono 16-bit PCM WAV. 녹음 중에 계속 디스크로 쓴다(메모리에 쌓지 않음).
  - `recording.json`: 녹음 정보 (아래 스키마). 메모·북마크가 들어올 때마다 원자적으로 다시 쓴다.
- **stdout**: JSON Lines 이벤트만 출력한다. 로그는 stderr로 보낸다.
- **stdin**: 한 줄에 명령 하나.
  - `bookmark`: 지금 시각에 북마크
  - `memo <텍스트>`: 지금 시각에 메모
  - `mark_edit <i> <텍스트>`: `marks[i]`(0부터, 남긴 순서) 메모의 글을 바꾼다. 북마크·없는 번호는 바꾸지 않는다 (v3.60)
  - `mark_delete <i>`: `marks[i]` 메모·북마크를 지운다. 둘 다 결과를 `marks` 이벤트(전체 목록)로 알리고 `recording.json`을 다시 쓴다
  - `pause`: 일시정지 (2026-10-14). 아래 "일시정지" 절을 본다
  - `resume`: 일시정지를 풀고 이어서 녹음
  - `mute`·`unmute`: 마이크 끄기·켜기 (2026-12-08). 아래 "마이크 끄기" 절을 본다
  - `stop`: 녹음을 마무리하고 종료 (일시정지 중에도 된다)
- **stdin이 닫히면(EOF) `stop`과 같이 처리한다.** 앱은 녹음 내내 stdin 파이프를 열어 둬야 한다.
- 녹음하는 동안(일시정지 포함) 컴퓨터가 유휴 잠자기에 들지 않게 한다(2026-12-08). macOS는 `ProcessInfo.beginActivity(.idleSystemSleepDisabled)`, Windows는 `SetThreadExecutionState(ES_SYSTEM_REQUIRED)`이고 화면은 꺼져도 된다. 프로세스가 끝나면 풀린다. `--fake`는 걸지 않는다. 덮개를 닫는 잠자기는 막지 못한다.
- SIGINT·SIGTERM을 받아도 `stop`과 같이 파일을 닫고 종료한다. 강제 종료돼도 WAV 헤더가 깨지지 않게 주기적으로 헤더를 갱신한다(또는 CAF로 쓰고 종료 시 변환).

이벤트:

```jsonc
{"event":"started","dir":"/…/recordings/01K…","tracks":["mic","system"],"sample_rate":48000,"started_at":"2026-10-02T14:00:00+09:00"}
{"event":"level","t":12.25,"mic":-23.1,"system":-41.7}        // 250ms마다, dBFS (트랙이 없으면 null)
{"event":"mark","t":95.0,"kind":"bookmark","text":null}
{"event":"mark","t":130.5,"kind":"memo","text":"예산 다시 확인"}
{"event":"marks","marks":[{"t":130.5,"kind":"memo","text":"예산 확인"}]}   // mark_edit·mark_delete 뒤의 전체 목록. 앱은 목록을 이것으로 바꾼다
{"event":"paused","elapsed":95.0}                             // 일시정지됨. elapsed = 멈춘 오디오 시각
{"event":"resumed","elapsed":95.0}                            // 계속함. elapsed는 paused와 같은 오디오 시각에서 이어진다
{"event":"muted","elapsed":120.5}                             // 마이크를 껐다. elapsed = 끈 오디오 시각
{"event":"unmuted","elapsed":180.0}                           // 마이크를 켰다
{"event":"warning","code":"system_zero","message":"시스템 오디오가 5초 동안 정확히 0입니다. 시스템 설정 > 개인정보 보호 > 화면 및 시스템 오디오 녹음 권한을 확인하세요"}
{"event":"warning","code":"mic_denied","message":"마이크 권한이 없습니다"}
{"event":"stopped","dir":"/…","duration":3605.2}
{"event":"error","message":"…"}                               // 치명적 오류 후 종료 코드 1
```

- `system_zero`: tap을 연 뒤 **처음 5초 동안 표본이 정확히 0만** 들어오면 권한 문제로 보고 **한 번만** 알린다. 0이 아닌 표본이 한 번이라도 들어오면 권한이 있는 것이므로 이후 무음(상대 음소거 등)에는 알리지 않는다. minutes·Meetily와 같은 방식이다.
- 그 밖의 경고 코드: `mic_restarted`·`system_restarted`(입출력 장치가 바뀌어 다시 연결함), `mic_failed`·`system_failed`(다시 연결 실패, 2초마다 재시도). 앱은 모르는 코드면 `message`를 그대로 보여 준다.
- 표본 속도(2026-11-16): 시스템 오디오 버퍼에는 tap 포맷이 아니라 aggregate 장치가 실제로 도는 속도(`kAudioDevicePropertyNominalSampleRate`)를 붙인다(블루투스 헤드셋이 통화 중 핸즈프리로 바뀌면 장치는 16 kHz인데 tap은 48 kHz라고 해 상대 목소리가 약 3배 빠르게 녹음됐다). 녹음 중 장치 속도나 tap 포맷의 속도가 바뀌면 기본 출력 장치가 바뀔 때처럼 다시 열고 `system_restarted`를 낸다(장치 알림은 몰려 오므로 두 트랙 모두 마지막 알림 0.3초 뒤에 한 번만 다시 연다. tap 포맷 비교 기준은 aggregate를 만든 뒤에 읽는다). IOProc는 버퍼 목록의 맨 뒤(tap) 버퍼만 쓴다(헤드셋 마이크 입력 스트림이 앞에 올 수 있다). 마이크는 에코 제거가 꺼져 있고 입력 유닛의 클라이언트 속도가 장치 속도와 다르면(44.1·96 kHz 인터페이스 등) 클라이언트 속도를 장치 속도로 맞춘 뒤 연다. 맞추고도 다르면 전처럼 `mic_failed`를 내고 2초마다 다시 연다. 48 kHz WAV로의 변환은 두 트랙 모두 이 속도에서 한다.
- 시작할 때 트랙을 열지 못하면(`started` 앞에 `<트랙>_failed`): **마이크는 다른 트랙(시스템 오디오)이 돌면 빼지 않는다**(2026-11-16). `started`·`recording.json`의 `tracks`에 남기고 2초마다 다시 열며, 열리면 `mic_restarted`를 내고 못 연 앞부분은 무음으로 채워 시스템 트랙과 시각을 맞춘다(화상회의 앱이 마이크를 잡는 중이면 시작이 실패할 수 있다. 예전에는 이때 녹음 전체에서 내 목소리가 빠졌다). 끝내 못 열면 `mic.wav`는 빈 WAV(헤더 44바이트)이고 코어는 빈 트랙을 건너뛴다. 시스템 오디오와 권한 거절(`mic_denied`)은 다시 열지 않고 빼며(대개 권한·OS 문제), 열린 트랙이 하나도 없으면(마이크만 녹음하는 대면 녹음에서 마이크 실패 등) `error`, 종료 코드 1이다. 시험용으로 `--fake`일 때만 `TRACTUS_REC_TEST_MIC_FAIL_UNTIL=<초>`가 그 녹음 시각까지 마이크를 열지 못하게 한다.
- `level`: `-100`은 완전한 무음 또는 그 구간에 표본 없음, `null`은 녹음하지 않는 트랙이다. 장치가 끊긴 동안은 무음으로 채워 두 트랙 길이를 맞춘다.
- 거부·종료: `<dir>`에 `mic.wav`·`system.wav`·`recording.json`이 이미 있으면 시작하지 않는다(`error`, 종료 코드 1). WAV 하나가 4 GiB(약 12.4시간)에 이르면 `error`를 내고 종료한다.
- 이벤트 JSON의 키 순서는 정해져 있지 않다.

#### 일시정지 (2026-10-14)

- `pause`·`resume` 명령은 `paused`·`resumed` 이벤트로 확인한다(`elapsed`는 초, 소수 둘째 자리). **이미 일시정지 중인 `pause`와 일시정지 중이 아닌 `resume`은 아무 일도 없다**(이벤트·경고 없음). 앱은 이벤트가 올 때만 상태를 바꾼다.
- **오디오 시계는 일시정지 시간을 뺀다.** `started` 이후 녹음된 시간만 센다. `level.t`, `mark.t`, `paused/resumed.elapsed`, `stopped.duration`, `recording.json`의 `duration`·`marks[].t`·`pauses[].at`이 모두 이 시계다. 앱은 `elapsed`를 이벤트에서만 받는다(벽시계 타이머로 세지 않는다).
- 일시정지 중에는 **두 트랙의 표본을 모두 버린다.** WAV에는 일시정지 구간이 없고(0으로 메우지도 않는다) 두 트랙은 계속 같은 길이다. 계속하면 같은 오디오 시각에서 이어 쓴다. 캡처 엔진은 계속 돌므로 macOS 마이크 사용 표시(주황 점)는 일시정지 중에도 켜져 있다. 마이크를 놓지 않는다.
- 일시정지 중에는 **`level` 이벤트를 내지 않는다**(`paused`와 `resumed` 사이에 없다). 앱은 `paused`를 받으면 미터를 비우고 `resumed` 뒤에 다시 받는다. 시스템 오디오 경고(`system_zero`)·장치 재연결 감시도 표본이 오는 동안만 동작한다.
- 일시정지 중에도 `bookmark`·`memo`는 받고, **멈춘 오디오 시각**(= `paused.elapsed`)에 찍는다.
- `stop`·SIGINT·SIGTERM·stdin EOF는 일시정지 중에도 똑같이 마무리한다(WAV 헤더 확정, `recording.json`, `stopped`). 이때 `duration`은 멈춘 오디오 시각이다. 일시정지 중에 강제 종료돼도 `pause` 시점까지는 WAV가 재생된다(헤더를 그때 갱신한다).
- 녹음을 시작하자마자(첫 표본 전) `pause`해도 된다. 첫 표본은 오디오 시각에 맞춰 놓이므로 일시정지 시간이 앞에 들어가지 않는다.

#### 마이크 끄기 (2026-12-08)

- `mute`·`unmute` 명령은 `muted`·`unmuted` 이벤트로 확인한다(`elapsed`는 오디오 시계, 소수 둘째 자리). **이미 꺼져 있는 `mute`, 꺼져 있지 않은 `unmute`, 마이크 트랙이 없는 녹음(`--no-mic`, 시작 때 빠진 마이크)의 `mute`는 아무 일도 없다**(이벤트·경고 없음). 앱은 이벤트가 올 때만 상태를 바꾼다. 시작은 늘 켜진 상태다.
- 끈 동안 **마이크 트랙에는 같은 길이의 0(무음)을 쓴다.** 캡처는 계속 돌고(마이크 사용 표시도 켜진 채), 두 트랙 길이·시각은 그대로 맞는다. 시스템 오디오 트랙·시계·`bookmark`·`memo`는 영향이 없다. 장치 버퍼 지연만큼(수십 ms) 끄기 직전 소리가 0이 될 수 있다.
- 끈 동안 `level.mic`은 `-100`이다(`system`은 그대로).
- 끄기는 일시정지·계속을 지나도 그대로다(일시정지 중에도 끄고 켤 수 있다. 그때 `elapsed`는 멈춘 오디오 시각이다). `stop`·SIGINT·SIGTERM·stdin EOF는 꺼진 채라도 똑같이 마무리하고, 열린 구간은 종료 시각에서 닫는다.

### `tractus-rec mic-permission [--request]` (v3.122)

마이크 권한만 JSON 한 줄로 출력하고 종료한다: `{"mic": "granted|denied|undetermined"}`. `--request`면 아직 묻지 않았을 때 macOS가 묻고(앱의 하위 프로세스라 Tractus 이름으로 뜬다) 답한 뒤의 상태를 낸다. `check`와 달리 시스템 오디오 tap을 열지 않는다. 시작 점검이 부른다(`permissions.rs`).

### `tractus-rec check`

권한 상태를 JSON 한 줄로 출력하고 종료한다: `{"mic":"granted|denied|undetermined","system":"ok|zero|error","macos":"26.6"}`. `system`은 1초 동안 tap을 열어 0이 아닌 표본이 들어오는지 본다(재생 중인 소리가 없으면 `zero`일 수 있으니 참고용).

### `tractus-rec mic-apps` (v3.121)

지금 마이크를 쓰는 프로세스를 JSON 한 줄로 출력하고 종료한다: `{"mic": [{"bundle_id": "us.zoom.xos", "pid": 123}], "running": ["보이는 앱 bundle id", …], "now": "2026-11-13T14:05:00+09:00"}`. Core Audio 프로세스 객체 목록(macOS 14+)의 `IsRunningInput`을 읽는다(소리·마이크 권한 없음). bundle id가 없는 프로세스(명령줄 도구)는 `""`. 자기 자신은 뺀다. `now`는 캘린더 일정과 같은 꼴의 로컬 시각이다. 통화 감지(§3.9)가 3초마다 부른다.

### `tractus-rec calendar access|request|list|next` (v3.38)

macOS 캘린더(EventKit) 읽기. 설계: [docs/design/calendar.md](../design/calendar.md). 모두 한 줄 JSON이고 권한이 없으면 목록은 빈 채 성공한다.

- `access` → `{"access": "granted|denied|undetermined|restricted|write_only"}` (묻지 않는다). `request` → 권한 창(처음일 때만) 뒤 같은 모양.
- `list` → `{"access", "calendars": [{"id", "title", "source"}]}` (계정 → 이름 순).
- `next [--ahead 분(1~1440, 기본 15)] [--exclude 캘린더ID]…` → `{"access", "events": [{"id", "title", "start", "end", "calendar", "attendees": ["이름"]}]}`. 끝나지 않았고 `ahead`분 안에 시작하는 일정을 시작 순으로(종일·제목 없음·취소·내가 거절한 일정 제외, 제목은 200자까지). 참석자는 이름 있는 사람만이고 **이메일은 내보내지 않는다**(`@`가 든 이름은 뺀다. 앱 `calendar::clean_event`·코어 `clean_event`도 같다).

### `recording.json`

```jsonc
{
  "schema_version": 1,
  "started_at": "2026-10-02T14:00:00+09:00",
  "duration": 3605.2,                 // 종료 시 채움, 녹음 중에는 null
  "tracks": {"mic": "mic.wav", "system": "system.wav"},
  "marks": [{"t": 95.0, "kind": "bookmark", "text": null}, {"t": 130.5, "kind": "memo", "text": "예산 다시 확인"}],
  "pauses": [{"at": 95.0, "wall_start": "2026-10-02T14:20:00+09:00", "wall_end": "2026-10-02T14:41:12+09:00"}],  // 추가 키(2026-10-14). 끝난 일시정지만 있고 없으면 []
  "mutes": [{"at": 120.5, "until": 180.0}]  // 추가 키(2026-12-08). 마이크를 끈 구간(오디오 시계). 끝난 것만 있고 없으면 []
}
```

- `duration`, `marks[].t`, `pauses[].at`은 **오디오 시계**(일시정지를 뺀 시각)다. 그래서 WAV 길이 = `duration`이고 WAV 위치 = `t`다. `pauses[].wall_start/wall_end`는 벽시계(로컬 오프셋 ISO, 초 단위)라서 일시정지가 실제로 언제였는지 알 수 있다. 일시정지 중에 종료하면 열려 있던 일시정지는 종료 때 닫힌다. `pauses`가 없는 옛 파일은 `[]`로 읽는다. `mutes[].at/until`도 오디오 시계이고 그 구간의 `mic.wav`는 0이다. 읽는 쪽은 지금 쓰지 않으며, 없는 옛 파일은 `[]`로 본다.

### 권한

- 실행 파일에 Info.plist(`NSMicrophoneUsageDescription`, `NSAudioCaptureUsageDescription`, `NSCalendarsFullAccessUsageDescription`)를 `-sectcreate __TEXT __info_plist`로 넣는다.
- 앱이 하위 프로세스로 실행하면 macOS는 권한을 **부모 앱**(Tractus.app)에 묻는다. 그래서 Tauri 앱의 Info.plist에도 같은 키를 넣는다.
