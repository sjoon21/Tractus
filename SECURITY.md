# Security policy

**English** · [한국어](#한국어)

## Reporting a vulnerability

Do not open a public issue. Use GitHub's [private vulnerability reporting](https://github.com/sjoon21/Tractus/security/advisories/new) for problems such as API key exposure, writing or deleting files outside the notes folder, or command injection.

Include:

- steps to reproduce the problem
- what an attacker could do, and what access they need
- the Tractus version and operating system

If an AI tool helped you find it, say so, and reproduce it yourself before reporting.

We reply in the private report. After a fix ships, the release notes and advisory credit you unless you prefer otherwise.

## Supported versions

Only the latest release is supported. Update in `Settings` › `Updates`, then check whether the problem remains.

## Data handling

Tractus keeps notes and recordings on your device. Summary and question content goes only to the AI provider you chose. See [How it works](docs/en/how-it-works.md).

## 한국어

Tractus의 보안 문제(API 키 노출, 노트 폴더 밖 파일 쓰기·지우기, 명령 주입 등)를 찾으셨다면 **공개 이슈에 올리지 말고** GitHub의 [비공개 취약점 신고](https://github.com/sjoon21/Tractus/security/advisories/new)로 알려 주세요.

- 재현 방법, 공격자가 할 수 있는 일, Tractus 버전과 운영체제를 함께 적어 주세요.
- AI 도구로 찾았다면 그 사실을 적고, 신고하기 전에 직접 재현해 주세요.
- 확인 결과는 신고 화면에서 답합니다. 고친 뒤에는 릴리스 노트와 보안 권고에 알린 분을 적습니다(원하지 않으시면 적지 않습니다).
- 지원하는 버전은 최신 릴리스 하나입니다. `설정` › `업데이트`에서 최신으로 올린 뒤 확인해 주세요.

데이터 흐름은 [동작 방식](docs/how-it-works.md)에 있습니다.
