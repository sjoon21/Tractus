# 보안 문제 알리기

Tractus의 보안 문제(API 키 노출, 노트 폴더 밖 파일 쓰기·지우기, 명령 주입 등)를 찾으셨다면 **공개 이슈에 올리지 말고**
GitHub의 [비공개 취약점 신고](https://github.com/sjoon21/Tractus/security/advisories/new)로 알려 주세요.

- 알려 주시면 확인 결과를 신고 화면에서 답합니다.
- 고친 뒤에는 릴리스 노트와 보안 권고(advisory)에 알린 분을 적습니다(원하지 않으시면 적지 않습니다).
- 지원하는 버전은 최신 릴리스 하나입니다. 앱 안 업데이트(`설정` › `업데이트`)로 최신으로 올린 뒤 확인해 주세요.

Tractus는 노트·녹음을 로컬 기기(macOS `~/Library/Application Support/dev.tractus.app/`, Windows `%APPDATA%\dev.tractus.app\`)에만 저장하고, 사용자가 고른 AI 공급자에만 요약·질문 내용을 보냅니다. 데이터 흐름은 [동작 방식](docs/how-it-works.md)에 있습니다.
