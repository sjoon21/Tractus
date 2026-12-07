# 설계: macOS 캘린더 일정으로 녹음하기

> **아카이브 문서 (Pure Rust 전환 이전 설계 기록):** v0.7.0~v0.7.1에서 Python 코어(`src/tractus/`)를 제거했으며 현행 구현은 `crates/`와 [ARCHITECTURE.md](../../ARCHITECTURE.md), [rust-core.md](rust-core.md)를 기준으로 합니다.

> 상태: 구현됨 (2026-10-16, v3.38, 브랜치 `feat/calendar`). 계약은 docs/desktop.md §1(`tractus-rec calendar`)·§2.19·§3.6, 문구는 WORDS.md §4.24.

## 한 줄 요약

설정에서 캘린더를 연결하면, 진행 중이거나 15분 안에 시작하는 일정 하나가 홈에 카드로 보인다. `녹음`을 누르면 그 일정 제목으로 녹음이 시작되고, 참석자 이름은 그 녹음의 음성 인식 힌트와 참석자 이름 고르기에 쓰이며, 일정 정보는 노트에 남는다.

## 결정 (2026-10-16, 사용자 선택)

1. **홈에는 곧 시작하는 일정 하나만.** 진행 중이거나 15분 안에 시작하는 일정(종일 일정 제외) 중 시작이 가장 이른 것. 없으면 카드가 없다.
2. **참석자 이름은 세 곳에:** 그 녹음의 음성 인식 힌트(자주 쓰는 단어 목록에는 넣지 않는다), 대화 내용의 참석자 이름 고르기, 노트의 일정 정보(`event.json`, Obsidian 속성 `attendees`).
3. **알림은 하지 않는다.** 알림 권한이 필요 없다.
4. **캘린더는 설정에서 고른다.** 처음에는 모두 읽고, 끈 캘린더 ID만 저장한다.
5. **홈의 `이번 주` 띠 (2026-11-05, 소유자 선택).** 월~일 7칸에 날마다 일정·그날 만든 노트를 점으로 보이고, 고른 날의 목록에서 일정(오늘 시작하고 끝나지 않은 것은 `이 일정으로 녹음`)과 노트(열기)를 보인다. 지난주·다음 주로 옮길 수 있다. 캘린더를 연결하지 않았으면 노트만 보인다. 그 일정으로 녹음한 노트는 일정 줄 아래에 들여 써서 보이고 그날의 노트 목록에서는 빠진다(2026-11-06, 아래 `event.json`의 `id`). **메모 준비(v3.132):** 이어진 노트가 없는 끝나지 않은 일정(종일 제외, 오늘이 아니어도)에 `메모 준비`가 있고, 그 일정으로 녹음하면 이어진 글만 있는 노트(여럿이면 가장 최근)에 녹음을 추가한다. 추가할 수 없으면 새 노트로 녹음한다(`week.eventAction`, docs/desktop.md §3.6). ID가 있는 노트는 시작한 날이 같으면 잇는다: 준비한 뒤 같은 날 안에서 시각이 옮겨져도 이어진다(다른 날로 옮겨지면 끊긴다. 반복 일정은 회차끼리 ID를 함께 써서 날로 가른다). 화면 문구는 WORDS.md §4.31.

## 읽는 쪽: `tractus-rec calendar` (EventKit, Swift)

Google·Exchange 계정도 macOS 캘린더에 추가돼 있으면 읽힌다(OAuth 없음). 권한은 `캘린더 전체 접근`이고 앱 Info.plist의 `NSCalendarsFullAccessUsageDescription`이 문구다. 녹음 프로그램은 앱의 하위 프로세스라 권한 창은 앱 이름으로 뜬다.

| 명령 | 출력 (한 줄 JSON) |
| --- | --- |
| `calendar access` | `{"access": "granted\|denied\|undetermined\|restricted\|write_only"}` (묻지 않는다) |
| `calendar request` | 권한 창을 띄우고 같은 모양 |
| `calendar list` | `{"access", "calendars": [{"id", "title", "source"}]}` |
| `calendar next --ahead 15 [--exclude ID]…` | `{"access", "events": [{"id", "title", "start", "end", "calendar", "attendees": ["이름"]}]}` |
| `calendar range --from YYYY-MM-DD [--days 7] [--exclude ID]…` | 같은 모양 + `all_day`. 그날 0시(이 Mac 시간대)부터 `days`일과 겹치는 일정, 종일 포함, 시작 순 (홈의 `이번 주` 띠, 앱 명령 `calendar_week`) |

- `next`는 끝나지 않았고 `ahead`분 안에 시작하는 일정을 시작 순으로 준다. 종일·제목 없는·취소된·내가 거절한 일정은 뺀다(제목은 200자까지 자른다). 참석자는 사람(`person`)이고 이름이 있는 사람만, 나(`isCurrentUser`)도 포함한다. **이메일은 내보내지 않는다:** 이름이 없는 초대 대상은 EventKit이 이메일을 이름에 넣으므로 `@`가 든 이름은 녹음 프로그램·앱·코어 세 곳에서 모두 뺀다.
- 권한이 없으면 `events`·`calendars`는 빈 목록이다(오류가 아니다).

## 노트에 남는 것: `event.json`

앱이 녹음을 시작할 때 녹음 폴더에 쓰고, 코어가 노트 폴더로 옮긴다(`memos.json`과 같은 방식). `메모 준비`로 만든 노트는 `tractus note new`의 `event`가 노트 폴더에 바로 쓴다(v3.132). transcript.json은 바꾸지 않는다.

```json
{"id": "<EventKit 일정 ID>", "title": "주간 개발", "start": "2026-10-16T10:00:00+09:00", "end": "2026-10-16T11:00:00+09:00", "calendar": "회사", "attendees": ["김민수", "이지은"]}
```

- 코어는 읽을 때 검사한다(`calendar_event.load_event`): 제목 1~200자, 시각은 ISO 8601, 참석자는 한 줄 80자 이하·중복 제거·50명까지. 깨졌으면 없는 것으로 본다. `id`(2026-11-06)는 선택 키다: 한 줄 256자 이하가 아니면 버린다(잇기만 못 한다).
- **일정과 노트 잇기(2026-11-06):** 앱 노트 목록(`MeetingInfo.event` = `{id?, title, start}`, Rust `calendar::note_event`)이 이것만 싣고, 이번 주 띠(`week.linked`)가 **시작 시각이 같은 순간이고 일정 ID가 같을 때** 잇는다. 반복 일정은 회차마다 ID가 같아 시작 시각으로 가른다. `id`가 없는 옛 노트는 제목이 같으면 잇는다(캘린더에서 제목을 바꾸면 끊긴다).
- **제목:** 녹음 노트의 기본 제목이 `녹음 HH:MM` 대신 일정 제목이 된다(바로 변환·나중에 변환 모두).
- **음성 인식 힌트:** 참석자 이름을 그 노트의 변환에만 `hotwords`로 더한다(`--term`과 같다). 나중에 변환(`--into`)도 노트 폴더의 `event.json`을 읽는다.
- **참석자 이름 고르기:** 대화 내용의 참석자 메뉴에 일정의 참석자 이름을 먼저 보인다. 고르면 기존 `이름 정하기`와 같다(목소리 제안이 아니라 사용자 확정).
- **Obsidian:** frontmatter에 `attendees: [..]`.
- 내보내기 묶음(ZIP)에 `event.json`이 들어간다.

## 앱

| 위치 | 내용 |
| --- | --- |
| 설정 `캘린더` | `캘린더 연결` 단추(권한 요청) → 연결되면 캘린더 목록 스위치. 거부됐으면 `시스템 설정 열기`. 설정 키 `calendar_enabled`(기본 꺼짐: 연결 전에는 아무것도 묻지 않는다)·`calendar_hidden`(끈 캘린더 ID) |
| 홈 | 연결돼 있으면 1분마다 `calendar next`를 부른다. 카드: 일정 제목, `10:00–11:00 · 진행 중`/`5분 뒤`, 참석자 수, `녹음` 단추 |
| 녹음 | `rec_start(flags, target, event)`가 녹음 폴더에 `event.json`을 쓴다 |

## 알아 둘 것

- **권한 창은 "책임 앱"이 정한다.** Finder에서 연 Tractus.app은 자기가 책임 앱이다. 터미널에서 `pnpm tauri dev`로 띄우면 터미널 앱이 책임 앱이 되고, 그 앱이 하드런타임인데 캘린더 entitlement가 없으면 macOS는 창을 띄우지 않는다(tccd: `requires entitlement com.apple.security.personal-information.calendars`). 그때 화면은 안내와 `시스템 설정 열기`를 보인다. 개발 중 확인은 `pnpm tauri build --debug --bundles app`으로 만든 앱을 `open`으로 연다.
- 정식 서명(하드런타임)을 켤 때를 위해 `Entitlements.plist`에 `com.apple.security.personal-information.calendars`를 넣어 두었다.

## 하지 않는 것

- 알림, 메뉴 막대 표시, 일정 목록 화면, 일정과 기존 노트 이어 붙이기.
- 참석자 이메일 저장, 캘린더 쓰기.
- 녹음을 자동으로 시작·종료하기.
