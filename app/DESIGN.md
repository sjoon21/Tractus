# 앱 화면 디자인 지침

macOS 노트 앱(Granola·Apple Notes) 톤. 무채색 바탕에 색은 의미로만 쓴다. Tailwind v4 + shadcn 방식의 부품(`src/components/ui/`, Radix 없이 네이티브 요소).
토큰은 `src/theme.css`가 원본이다. 전역 바탕 규칙은 `src/base.css`, 상태가 많은 노트 화면 선택자(대화 내용·참석자·재생 막대)는 `src/components/note/note.css`에 있다(둘 다 `components` 레이어라 Tailwind 유틸리티가 이긴다).

## 1. 색 (의미로만)

| 토큰 (Tailwind) | 뜻 |
| --- | --- |
| `background` / `foreground` | 본문 바탕·글자 |
| `muted-foreground` / `subtle-foreground` | 보조 글자 / 더 옅은 글자(개수·시각). 둘 다 글자라 바탕 위 4.5:1 이상이다(라이트에서는 둘이 거의 같고 차이는 크기로 둔다) |
| `sidebar`, `sidebar-accent` | 왼쪽 목록 바탕, 그 안의 가리킴·선택 |
| `accent` | 본문 쪽 가리킴·선택 바탕 |
| `border`, `border-strong`, `input` | 선, 강한 선, 입력 테두리 |
| `rec`, `rec-wash` | 지금·녹음·재생 위치 (시스템 빨강). 점·선·재생 위치·아이콘에만 쓴다(글자로는 3.5:1) |
| `rec-ink` / `rec-strong` | 빨강 **글자** / 흰 글자를 얹는 빨강 **바탕**(`Button` `rec`). 4.5:1 이상 |
| `memo`, `memo-wash` | 사람이 남긴 것: 메모·북마크·고친 문장·즐겨찾기 |
| `ring` | 키보드 초점 (시스템 파랑). 투명도 없이 2px(`focus-visible:ring-2 ring-ring`): 옅게 그리면 3:1이 안 된다 |
| `destructive` | 되돌리기 어려운 동작 하나 (삭제) |
| `--spk-0…7` | 참석자 색 (`Speakers.spkStyle`) |

- 테마는 `<html data-theme="light|dark">`(`themePref.ts`). `dark:` 변형을 거의 쓸 일이 없다: 토큰이 알아서 바뀐다.
- 빨강 바탕 블록·큰 색 면을 만들지 않는다. 강조는 글자색·얇은 선·옅은 wash.

## 2. 글자 크기 (px)

| 쓰임 | 클래스 |
| --- | --- |
| 노트 제목 | `text-[22px] font-semibold tracking-tight` |
| 화면 머리(설정·모델·검색) | `PageHeader` (15px semibold) |
| 구역 제목 | `text-[13px] font-semibold` |
| 기본 UI 글자·단추·입력 | `text-[13px]` |
| 읽는 글(대화 내용·메모 본문) | `text-[15px] leading-7` |
| 오른쪽 패널 읽는 글(요약·답) | `text-[14px] leading-6` |
| 보조·메타·설명 | `text-xs` (12px) `text-muted-foreground` |
| 배지·단축키 | 11px (`Badge`, `Kbd`) — 이보다 작게 쓰지 않는다 |

- 대문자 자간 넓힌 eyebrow(`letter-spacing: .14em`)를 쓰지 않는다. 숫자는 `tabular-nums`.

## 3. 크기·간격

- 조작 높이: 기본 `h-8`, 작은 것 `h-7`(목록·툴바), 아이콘 단추 `size-7`/`size-8`. 노트·녹음 화면 Dock은 M 크기(`Dock size="md"`: 알약 높이 약 52px, 택트는 알약 앞 끝에 걸쳐 솟은 60px 원(`lead`)에 얼굴 56px, 탭 `h-[34px]`·14px, 아이콘 단추 34px). 단추는 내용만큼 넓다(폭을 늘이지 않는다). 입력창은 한 줄 값이면 `max-w-sm`~`max-w-md`, 경로처럼 긴 값만 넓게.
- 화면 여백: 본문 `px-6`~`px-8`, 구역 사이 `gap-8`, 구역 안 `gap-2`~`gap-3`. 모서리는 `theme.css` 토큰대로 `rounded-sm`(6px)·`rounded-md`(8px, 단추·입력·카드)·`rounded-lg`(12px, 대화상자·메뉴)와 배지·키 표시의 4px만.
- 창 맨 위 52px은 신호등 단추·창 끌기 자리다(`data-tauri-drag-region`). 화면 머리는 `PageHeader`를 쓰면 맞는다.

## 4. 부품

- `Button` — `variant`: `default`(그 화면의 주 동작 하나), `outline`, `secondary`, `ghost`(툴바·부차 동작), `destructive`(확인 창의 삭제, 사이드바 줄을 밀어 나오는 `삭제` 단추), `rec`, `link`. `size`: `sm`·`default`·`lg`·`icon`·`icon-sm`. 옛 `.text-button`(밑줄 글자 단추)은 `ghost` `sm` 또는 `link`로.
- `Input`, `Textarea`, `Select`(네이티브), `Switch`(켜고 끄는 설정), `checkClass`(체크박스·라디오), `Kbd`, `Badge`(`default`·`memo`·`rec`·`outline`), `Progress`(값 0..1 또는 null).
- `Empty`(`components/ui/empty.tsx`) — 빈 상태. 제목 한 줄 + 짧은 설명 + 단추 하나까지, 상자·아이콘 칩 없이 가운데.
- `Section` + `Row` — 설정처럼 이름/조작이 짝인 목록(macOS 시스템 설정의 묶음 카드). `PageHeader`(뒤로 + 제목 + 동작) + `PageBody`(가운데 읽기 폭).
- `Dock` + `DockGroup`(`components/ui/dock.tsx`) — 가운데 화면 아래에 뜨는 알약 모양 도구 막대. 자주 쓰는 것(패널 탭·도구)만 모으고 묶음 사이는 구분선. 좁으면 가로 스크롤(줄을 바꾸지 않는다). 같은 동작을 도크와 다른 자리에 두 번 두지 않는다. 예외: 맨 앞 택트 단추의 메뉴(`components/note/TactMenu.tsx`)는 오른쪽 패널 동작(요약·회의록·노트 완성·질문)의 지름길이다. 누르면 그 패널을 열고 패널의 지금 선택으로 시작한다(docs/design/tact.md 3.2).
- 확인 대화상자: `ConfirmDialog`(`src/ConfirmDialog.tsx`, 클래스 `DIALOG*`는 `components/ui/dialog.ts`). 되돌리기 어려운 결과를 알리는 주의 문장은 `warning`(`DIALOG_WARN`: 위험 색 글자 + 얇은 선 + 옅은 바탕, 본문 위)으로 한 문장만.
- 메뉴·팝오버: `Popover`/`ItemMenu`(`src/Popover.tsx`), 클래스 `MENU`·`MENU_ITEM`(`src/components/menu.ts`).
- 아이콘: `lucide-react` 16px(`[&_svg]:size-4`). 아이콘만 있는 단추에는 `aria-label`과 `title`.
- 모델·도구가 없어 못 쓰는 단추는 반드시 `GatedButton`(이유 팝오버). `className`에 `buttonVariants(...)`를 넘긴다.

## 5. 규칙

- **문구**: 화면 문구·`aria-label`을 바꾸거나 지우기 전에 저장소 루트의 `WORDS.md`를 읽는다. 용어를 바꾸지 않는다. 화면을 어지럽히는 긴 안내는 줄이거나 `title`(툴팁)로 옮겨도 된다.
- **설명보다 상태·빈 값 침묵 (v3.104, 2026-12-02 보강)**: 상태는 글이 아니라 화면이 보인다(시계가 멈추고 흐려짐, 단추 이름이 바뀜, 점·아이콘).
  - **자명한 라벨에는 `hint`를 두지 않는다.** 설정·대화상자에서 설명을 남기는 경우는 모르면 손해 보는 사실(메모리·용량 부담, 외부 전송, 데이터 손실, 되돌릴 수 없는 결과)뿐이며 **한 문장**으로 끝낸다. 내부 구현 수치(`10초`), 화면 새로고침 예고, 조작법 해설은 본문에 쓰지 않는다(필요하면 `title` 툴팁이나 `docs/usage.md`로 옮긴다).
  - **정상(`ok`)·빈 값(`요약 없음`, `미등록`, `폴더 없음`)은 글자로 보고하지 않는다.** 점검 화면에서 통과한 항목은 제목과 상태 아이콘만 보이고 조치가 필요한 항목(`warn`·`blocked` 또는 고치는 단추가 있는 행)만 설명을 펼친다. 값이 비어 있을 때는 비우거나 짧은 동작(폴더 아이콘, `태그 추가`)만 둔다.
  - **같은 숫자를 한 패널에 중복 표시하지 않는다.** 펼쳐진 목록 머리글에는 개수를 붙이지 않고, 접혀 있을 때나 걸러졌을 때(`보이는 수 / 전체 수`)만 숫자를 노출한다.
  - **완료 토스트는 결과만 말한다.** 뒤에 사용법이나 효능 설명(`단어를 누르면…`, `(다음 녹음부터…)`)을 덧붙이지 않는다.
  - **개발·문제 해결용 고급 설정은 기본으로 접어 둔다**(`<details>` 등). 값이 기본값에서 바뀌어 있을 때만 펼쳐 보인다.
  - 끝나면 WORDS.md §5 금지어 검사(출력 없음).
- **상자보다 여백 (v3.106)**: 구역은 제목과 여백으로 나눈다. 테두리 상자·그림자·흐림, 색 동그라미 안의 아이콘(아이콘 칩)은 묶음이 꼭 필요한 것(달력 칸, 닫을 수 있는 시작하기 목록)에만 쓴다. 사이드바·메뉴에 이미 있는 만들기 동작을 화면에 큰 타일로 다시 두지 않는다.
- **동작**: 키보드·초점·`role`·`aria-*`·`id`(다른 곳이 찾는 것)·테스트가 찾는 클래스는 그대로 둔다. 로직은 바꾸지 않는다(이 작업은 겉모습이다).
- **초점·대비 (v3.134, 디자인 점검)**: 누를 수 있는 것은 모두 키보드 초점에서 `ring`이 보인다(바탕만 바뀌는 초점은 1.2:1이라 안 보인다: 메뉴 항목은 `ring-inset`). 초점 링은 바로 나타난다(`transition`에 `box-shadow`를 넣지 않는다). 글자 색은 바탕 위 4.5:1 이상이다: 새 글자 색을 정하면 라이트·다크와 사이드바·선택 줄 바탕에서 잰다.
- **움직임**: 크기·위치가 바뀌는 애니메이션은 `transform`(`scaleX`·`scaleY`·`translate`)으로 한다. `width`·`height`를 transition하지 않는다. 움직임 줄이기는 `base.css`가 모두 끈다.
- **CSS**: 화면 모양은 Tailwind 클래스로 쓴다. 클래스 이름에 `aria-disabled`·`disabled` 글자를 쓰지 않는다(테스트가 HTML에서 그 속성을 찾는다): `gated:`·`off:` 변형을 쓴다.
- **부품 갤러리**: `pnpm dev` 중 `/gallery.html`이 `components/ui`의 부품(색·글자 크기·Button·Badge·Empty·입력·Section·Dock·메뉴·대화상자)을 한 페이지에 모아 라이트·다크로 보여 준다(`src/preview/gallery.tsx`, 빌드에는 안 들어간다). 새 부품을 만들면 거기에 한 줄 더한다.
- **확인**: `pnpm dev`(또는 `pnpm tauri dev`) 중에 `/preview.html`이 가짜 데이터로 앱을 띄운다(`src/preview/main.tsx`). 라이트·다크, 창 폭 900·1280·1600에서 본다. 넘치는 글자·잘린 단추·가로 스크롤이 없어야 한다.
