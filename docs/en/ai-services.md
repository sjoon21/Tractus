# AI providers and keys

[한국어](../ai-services.md) · **English**

Summaries, Enhance, and Tact require an OpenAI-compatible LLM API. Recording, transcription, semantic smart search, and export work completely locally without any API key.

- **App Settings:** Under Settings › `AI summaries and questions`, pick an AI provider (Upstage, OpenAI, Claude, Gemini, or `Custom`), enter its URL, API key, and AI model, and click `Test connection` (Settings saves your input first). Each provider's key is stored per-provider only in the app settings directory (macOS `~/Library/Application Support/dev.tractus.app/` `0600`, Windows `%APPDATA%\dev.tractus.app\`) and never in your notes folder.
  - Default provider URLs are pre-filled. OpenAI and `Custom` require an AI model name; Gemini defaults to `gemini-flash-latest` when left empty.
  - `Custom` accepts any OpenAI-compatible endpoint (Ollama, vLLM, LM Studio, OpenRouter, or a company gateway); loopback addresses (`localhost`, `127.0.0.1`, `::1`) require no API key.
  - When multiple providers are registered, you can switch providers per request from the Summary tab or Tact input (`Use as default` sets the initial choice). `Load AI models` populates suggestions from the provider's `/models` endpoint. API keys must be at least 5 characters.
- **Terminal (CLI):** Put keys in `.env.local` at the repository root (gitignored). Precedence is shell environment > `.env.local` > `.env`. Verify connectivity with:

```bash
# .env.local
UPSTAGE_API_KEY=up_...
```

```bash
tractus llm test --provider claude
```

### Summaries, decisions and to-dos

Only OpenAI-compatible HTTP APIs with API keys are supported. Select a provider via `TRACTUS_LLM_PROVIDER` or `--provider`, override URL with `TRACTUS_LLM_BASE_URL`, and override model with `TRACTUS_LLM_MODEL`. Per-provider variables use `UPSTAGE_`, `OPENAI_`, `ANTHROPIC_`, or `GEMINI_` followed by `BASE_URL` or `MODEL` (see `.env.example`). Precedence is CLI flags > global `TRACTUS_LLM_*` (when provider matches or is unset) > per-provider variables > defaults. Query available models via `tractus llm models --provider gemini`.

| Provider | Key | Default model | Notes |
| --- | --- | --- | --- |
| `upstage` | `UPSTAGE_API_KEY` | `solar-pro4` | Verified for summaries & Tact |
| `openai` | `OPENAI_API_KEY` | None (`--model` required) | Temperature omitted (`gpt-5` and o-series reject non-default temperature) |
| `claude` | `ANTHROPIC_API_KEY` | `claude-sonnet-5-5` | Uses Anthropic OpenAI-compatibility endpoint; temperature omitted |
| `gemini` | `GEMINI_API_KEY` | `gemini-flash-latest` (alias avoids `gemini-2.5-flash` 404s) | URL `https://generativelanguage.googleapis.com/v1beta/openai` |
| `custom` | `TRACTUS_LLM_API_KEY` (optional for `localhost`) | None (`TRACTUS_LLM_BASE_URL` and `--model` required) | Any OpenAI-compatible server |
| `gemma-local` | None (`localhost:11434`) | `gemma4:31b` | Requires local server (e.g. Ollama) |

With `TRACTUS_LOCAL_ONLY=1`, any provider URL whose parsed host is not `localhost`, `127.0.0.1`, or `::1` is blocked. Today the app calls AI with an API key or a local server. Tools such as Claude Code and Codex can connect over [MCP](mcp.md) and read your notes with their own account.

### Smart search embeddings (100% local)

Smart search executes strictly on-device with no remote embedding API calls (the earlier Upstage `solar-embedding-2` remote search option was removed in `PR #163`). Semantic search works offline with zero API keys.

| Model (`TRACTUS_EMBED`) | Default & platform | Dimensions | Highlights |
| --- | --- | --- | --- |
| **KURE-v3** (`kure`) | **Default on macOS (MLX 8-bit) & Windows (ONNX INT8)** | Matryoshka 1024-dim | Korean-first and bilingual meeting retrieval |
| **Qwen3-Embedding 0.6B** (`qwen`) | Optional on macOS (MLX 8-bit) | 1024-dim | Smaller footprint (~650 MB) and broad multilingual coverage |

- **Switching models:** Choose between `KURE-v3 (Recommended)` and `Qwen3-Embedding 0.6B (Lightweight / Multilingual)` (macOS) in Settings › `Smart search engine`, or pass `TRACTUS_EMBED=kure|qwen` on the CLI. When the active embedding model changes, `tractus-index` automatically clears stale vectors and re-embeds notes on-device.
- If no embedding model is downloaded yet, search still works using Korean syllable-bigram keyword matching (`SQLite FTS5`); run `tractus index` after downloading a model to backfill missing vectors.
