# AI providers and keys

[한국어](../ai-services.md) · **English**

Summaries, Enhance, and Tact require an OpenAI-compatible LLM API. Recording, transcription, semantic smart search, and export work completely locally without any API key.

- **App Settings:** Under Settings › `AI summaries and questions`, pick an AI provider, enter its URL, API key, and AI model, and click `Test connection` (Settings saves your input first). Each provider's key is stored per-provider only in the app settings directory (macOS `~/Library/Application Support/dev.tractus.app/` `0600`, Windows `%APPDATA%\dev.tractus.app\`) and never in your notes folder.
  - Default provider URLs are pre-filled. OpenAI and `Custom` require an AI model name; Gemini defaults to `gemini-flash-latest` when left empty.
  - **OpenRouter:** Click `Sign in with OpenRouter`, approve in your browser, and the key is saved for you. You can also paste a key. Every request asks OpenRouter to skip hosts that collect user data (`data_collection: deny`).
  - **ChatGPT (preview):** Click `Continue with ChatGPT` and approve in your browser. Summaries and questions then count toward your Plus or Pro plan, with no API key. Manage usage and limits in [ChatGPT settings](https://chatgpt.com/settings/usage). Sign-in details are stored only in `chatgpt.json` in the app settings directory. OpenAI offers this as a preview, so it may change.
  - **AI on this Mac:** When Ollama or LM Studio is open, Settings marks it `Running`. No key is needed; just choose an AI model. For Ollama, Tractus raises the context size to fit the note. If the note still does not fit, you see an error instead of a silently shortened note.
  - **OpenAI-compatible servers:** Register several servers (vLLM, a company gateway), each with its own name. Loopback addresses (`localhost`, `127.0.0.1`, `::1`) require no API key.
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

Select a provider via `TRACTUS_LLM_PROVIDER` or `--provider`, override URL with `TRACTUS_LLM_BASE_URL`, and override model with `TRACTUS_LLM_MODEL`. Per-provider variables use `UPSTAGE_`, `OPENAI_`, `ANTHROPIC_`, `GEMINI_`, `OPENROUTER_`, `OLLAMA_`, or `LMSTUDIO_` followed by `BASE_URL` or `MODEL` (see `.env.example`). Precedence is CLI flags > global `TRACTUS_LLM_*` (when provider matches or is unset) > per-provider variables > defaults. Query available models via `tractus llm models --provider gemini`.

| Provider | Key | Default model | Notes |
| --- | --- | --- | --- |
| `upstage` | `UPSTAGE_API_KEY` | `solar-pro4` | Verified for summaries & Tact |
| `openai` | `OPENAI_API_KEY` | None (`--model` required) | Temperature omitted (`gpt-5` and o-series reject non-default temperature) |
| `claude` | `ANTHROPIC_API_KEY` | `claude-sonnet-5-5` | Uses Anthropic OpenAI-compatibility endpoint; temperature omitted |
| `gemini` | `GEMINI_API_KEY` | `gemini-flash-latest` (alias avoids `gemini-2.5-flash` 404s) | URL `https://generativelanguage.googleapis.com/v1beta/openai` |
| `openrouter` | `OPENROUTER_API_KEY` | None (`--model` required) | Temperature omitted. Lists only AI models with structured output |
| `chatgpt` | Sign in from the app (`CHATGPT_ACCESS_TOKEN` in a terminal) | None (`--model` required) | Uses only the Responses endpoint; temperature omitted |
| `ollama` | None (`OLLAMA_API_KEY` if you turned on authentication) | None (`--model` required) | URL `http://localhost:11434/v1`; chats use Ollama's own `/api/chat` |
| `lmstudio` | None (`LMSTUDIO_API_KEY` if you turned on authentication) | None (`--model` required) | URL `http://localhost:1234/v1`. Set the context size in LM Studio |
| `custom` | `TRACTUS_LLM_API_KEY` (optional for `localhost`) | None (`TRACTUS_LLM_BASE_URL` and `--model` required) | Any OpenAI-compatible server |
| `gemma-local` | None (`localhost:11434`) | `gemma4:31b` | Requires local server (e.g. Ollama) |

With `TRACTUS_LOCAL_ONLY=1`, any provider URL whose parsed host is not `localhost`, `127.0.0.1`, or `::1` is blocked. Ollama cloud models (`…-cloud`, `…:cloud`) are blocked too, because they leave this Mac even when called through localhost. The app calls AI with an API key, a ChatGPT sign-in, or a local server. Tools such as Claude Code and Codex can connect over [MCP](mcp.md) and read your notes with their own account.

### Smart search embeddings (100% local)

Smart search executes strictly on-device with no remote embedding API calls (the earlier Upstage `solar-embedding-2` remote search option was removed in `PR #163`). Semantic search works offline with zero API keys.

| Model (`TRACTUS_EMBED`) | Default & platform | Dimensions | Highlights |
| --- | --- | --- | --- |
| **KURE-v3** (`kure`) | **Default on macOS (MLX 8-bit) & Windows (ONNX INT8)** | Matryoshka 1024-dim | Korean-first and bilingual meeting retrieval |
| **Qwen3-Embedding 0.6B** (`qwen`) | Optional on macOS (MLX 8-bit) | 1024-dim | Smaller footprint (~650 MB) and broad multilingual coverage |

- **Switching models:** Choose between `KURE-v3 (Recommended)` and `Qwen3-Embedding 0.6B (Lightweight / Multilingual)` (macOS) in Settings › `Smart search engine`, or pass `TRACTUS_EMBED=kure|qwen` on the CLI. When the active embedding model changes, `tractus-index` automatically clears stale vectors and re-embeds notes on-device.
- If no embedding model is downloaded yet, search still works using Korean syllable-bigram keyword matching (`SQLite FTS5`); run `tractus index` after downloading a model to backfill missing vectors.
