# 데스크톱 앱 계약

Tractus 데스크톱 앱, `tractus` 명령, 녹음 프로그램 `tractus-rec` 사이의 약속이다. 셋은 따로 빌드되므로 이벤트·파일·오류 코드를 바꾸면 양쪽을 같은 PR에서 고친다.

절 번호는 문서를 나눈 뒤에도 그대로다. `desktop.md §2.15`는 `commands.md`의 2.15절이다.

| 절 | 문서 | 내용 |
| --- | --- | --- |
| §1 | [desktop/recorder.md](desktop/recorder.md) | `tractus-rec` 명령, stdout 이벤트, `recording.json`, 권한 |
| §2 | [desktop/commands.md](desktop/commands.md) | `tractus` 명령, JSON Lines 이벤트, 오류 코드, 저장 형식 |
| §3 | [desktop/app.md](desktop/app.md) | Tauri 앱의 동작, 메뉴 막대, 업데이트, 택트 |

```text
React 화면 ── invoke ──▶ Rust 백엔드
                          ├─ 프로세스 안: 노트 편집·정리·검색·AI 호출·내보내기·모델 관리
                          ├─ 하위 프로세스: tractus-rec record        (stdout JSON 이벤트, stdin 명령)
                          ├─ 하위 프로세스: tractus transcribe·align  (--progress-json)
                          └─ 하위 프로세스: tractus live              (녹음 중 미리보기, 설정에서 켰을 때)
```
