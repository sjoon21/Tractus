# Claude Code · Codex · Antigravity 연동 (MCP)

**한국어** · [English](en/mcp.md)

AI 에이전트 CLI가 Tractus를 MCP 도구로 연결해 로컬 노트를 검색하고, `[노트 제목 00:05:31]` 형식으로 근거를 인용하며, 요약을 직접 저장합니다. **MCP 서버는 LLM을 호출하거나 API 키를 받지 않습니다.** 추론은 각 에이전트 CLI가 자신의 구독이나 키로 처리합니다.

## 앱에서 연결 (가장 간단)

앱 설정 › `AI 앱에서 연결`에서 Claude Code · Codex · Claude(데스크톱 앱)의 `연결`을 누릅니다. 바뀔 파일을 보여 주고, 확인한 뒤에만 고칩니다. macOS와 Windows에서 같은 방식입니다.

| AI 앱 | 바뀌는 파일 | 연결한 뒤 |
| --- | --- | --- |
| Claude Code | `~/.claude.json` (`claude mcp add`) | 새로 시작 |
| Codex | `~/.codex/config.toml` (`codex mcp add`) | 새로 시작 |
| Claude 데스크톱 앱 | `claude_desktop_config.json` (`mcpServers.tractus`만 추가) | 완전히 종료한 뒤 다시 열기 |

등록되는 명령은 `<앱 안의 tractus> mcp --app`입니다. `--app`은 앱 설정의 데이터 폴더·모델 폴더·스마트 검색 엔진을 따르고, 작업 중인 프로젝트 폴더의 `.env`는 읽지 않습니다. 데이터 폴더를 옮겨도 다시 연결할 필요가 없습니다.

## Claude Code 플러그인 (macOS)

macOS에서 Tractus 앱을 설치했다면 아래 한 줄로 연결이 끝납니다. 플러그인이 `tractus` 바이너리와 데이터 폴더를 자동으로 찾습니다.

```text
/plugin install tractus --marketplace sjoon21/Tractus
```

터미널에서 설치할 때는 `claude plugin marketplace add sjoon21/Tractus && claude plugin install tractus@tractus`를 실행합니다(Claude Code 2.1.275 이상은 `--marketplace` 한 번에 설치 가능).

- **찾는 순서** (`plugins/tractus/bin/tractus-mcp`):
  - `tractus`: `TRACTUS_BIN` → 앱 설정의 직접 지정 경로 → `/Applications/Tractus.app`·`~/Applications/Tractus.app` 내부(`Contents/Resources/runtime/bin/tractus`) → `~/.local/bin`·`/opt/homebrew/bin` → `PATH`
  - 데이터 폴더: `TRACTUS_HOME` → 앱 설정 데이터 경로 → `~/Tractus`
  - 모델 폴더: `TRACTUS_MODELS_DIR` → 앱 설정 → 코어 기본값
- **직접 지정:** 자동 탐색이 안 되면 `/plugin` › Installed › tractus › Configure options에서 `tractus executable`·`Tractus data folder`를 넣거나 `--config tractus_bin=/path --config tractus_home=/path`로 지정합니다.
- **포함 구성:** MCP 서버 `tractus`, 회의 검색 스킬 `meetings`, 기간 회고 명령 `/tractus:recap [기간]`.
- **보안 경계:** 서버는 `TRACTUS_HOME`을 작업 폴더로 띄워 다른 프로젝트 폴더의 `.env`를 읽지 않으며, `TRACTUS_HOME` 안의 노트만 조회합니다.
- **Windows 안내:** 플러그인 실행기(`bin/tractus-mcp`)가 bash 스크립트이므로 Windows에서는 위의 `앱에서 연결`을 쓰세요.

## 직접 연결 (Antigravity · 앱 없이 CLI만 쓸 때)

앱이 설치되어 있으면 아래 명령에서 `TRACTUS_HOME`을 빼고 `mcp` 뒤에 `--app`을 붙여도 됩니다.

앱을 한 번 열면 백그라운드에서 검색 색인을 맞춥니다. 앱 없이 CLI만 쓸 때는 먼저 로컬 임베딩(`KURE-v3`) 색인을 한 번 돌립니다.

```bash
tractus index
```

실행 파일 경로는 설치 방식에 따라 아래 중 하나를 넣습니다.
- **설치한 앱:** macOS `/Applications/Tractus.app/Contents/Resources/runtime/bin/tractus` / Windows `%LOCALAPPDATA%\Tractus\runtime\tractus.exe`
- **소스 빌드:** `app/src-tauri/target/release/tractus` (Windows는 `tractus.exe`)

**Claude Code** — 서버 이름을 `-e` 앞에 둡니다.

```bash
# macOS (앱 설치 기준 예시)
claude mcp add -s user tractus -e TRACTUS_HOME=$HOME/Tractus \
  -- /Applications/Tractus.app/Contents/Resources/runtime/bin/tractus mcp
```

```powershell
# Windows (PowerShell 예시)
claude mcp add -s user tractus -e TRACTUS_HOME=$env:USERPROFILE\Tractus `
  -- "$env:LOCALAPPDATA\Tractus\runtime\tractus.exe" mcp
```

**Codex CLI** — Codex는 셸 환경변수를 MCP 서버에 넘기지 않으므로 `env`를 반드시 적습니다(`~/.codex/config.toml`).

```toml
[mcp_servers.tractus]
command = "/Applications/Tractus.app/Contents/Resources/runtime/bin/tractus"
args = ["mcp"]
env = { TRACTUS_HOME = "/Users/me/Tractus" }
# 읽기 도구는 자동 승인됩니다. 요약 저장(save_summary)까지 묻지 않고 쓰려면 아래 줄을 켭니다.
# tools.save_summary.approval_mode = "approve"
```

**Antigravity CLI (`agy`)**

```bash
agy mcp add --env TRACTUS_HOME=$HOME/Tractus \
  tractus /Applications/Tractus.app/Contents/Resources/runtime/bin/tractus mcp
```

헤드리스(`agy -p`)에서 쓰려면 `~/.gemini/antigravity-cli/settings.json`의 `permissions.allow`에 `"mcp(tractus/*)"`를 추가합니다. (모델 경로가 기본값과 다르면 `TRACTUS_MODELS_DIR`도 함께 넘기세요.)

## 제공 도구 (8종)

| 도구 | 기능 |
| --- | --- |
| `status` | 데이터 위치, 색인 상태, 벡터 수 확인 (결과가 비어 보이면 먼저 확인) |
| `search_meetings` | 하이브리드 검색(`KURE-v3`/`Qwen3` + FTS5), 날짜·노트·태그·폴더 필터, 세그먼트/메모 인용 표기 |
| `list_meetings` | 기간·필터별 노트 목록 |
| `get_transcript` | 대화 본문과 메모 내용 조회 (교정 텍스트 반영, 페이지 단위) |
| `get_summary` / `list_action_items` | 저장된 요약(`template` 지정) 및 할 일 조회 |
| `get_live_transcript` | 녹음 중인 대화의 확정된 줄 (`after`로 새 줄만). 설정에서 켠 때만 |
| `save_summary` | 에이전트가 작성한 요약을 스키마 검증 후 저장 (유일한 쓰기 도구) |

### 노트 링크

검색 결과·노트 목록·할 일·대화 내용에는 `link`(`tractus://note/<노트 id>?line=<줄 id>`)가 함께 나옵니다. 누르면 Tractus 앱이 그 노트의 그 줄을 엽니다. AI 앱에 따라 이런 링크를 누를 수 없게 표시할 수 있습니다.

### 녹음 중 대화 읽기 (macOS)

기본은 꺼져 있습니다. 앱 설정에서 `실시간 텍스트 변환`과 `녹음 중 대화도 읽기`를 모두 켜면 다음 녹음부터 `get_live_transcript`로 읽을 수 있습니다. 확정된 줄은 녹음하는 동안만 `$TRACTUS_HOME/recordings/.live-<녹음 id>.jsonl`(POSIX `0600`)에 있고, 녹음이 끝나면 지워집니다.

예시: `claude -p "지난 분기 GPU 서버 구매 결정이 어떻게 바뀌었는지 내 노트에서 찾아서 근거와 함께 알려줘"`

AI Hub처럼 재배포가 금지된 데이터의 전사가 들어 있는 폴더는 MCP에 연결하지 마세요. 에이전트가 읽은 텍스트는 해당 에이전트의 LLM 공급자로 전달됩니다.
