import { describe, expect, it, vi } from "vitest";
import { PROVIDERS } from "./ask";
import { errorView } from "./lib";
import {
  chatModels,
  choicesIn,
  newServerId,
  baseUrlWarning,
  defaultBaseUrl,
  defaultModel,
  formProblem,
  HTTP_WARNING,
  isLlmChoice,
  isLoopbackUrl,
  keyProblem,
  keyReady,
  pickService,
  readChoice,
  showServicePicker,
  writeChoice,
  EMBED_CONFIRM,
  EMBED_LABEL,
  EMBED_OPTIONS,
  LLM_CHOICES,
  llmErrorView,
  normalizeBaseUrl,
  PRIVACY_NOTE,
  PROVIDER_ERROR_CODES,
  providerNote,
  providerDisplayName,
  testOkText,
  toForm,
  toStored,
} from "./llmKey";

describe("keyProblem", () => {
  it("accepts a trimmed key of 5 to 200 characters", () => {
    expect(keyProblem("  test-key-123\n")).toBeNull();
    expect(keyProblem("a".repeat(5))).toBeNull();
    expect(keyProblem("a".repeat(200))).toBeNull();
  });
  it("rejects empty, short, long, and whitespace or control characters inside", () => {
    expect(keyProblem("   ")).toBe("API 키를 입력하세요.");
    expect(keyProblem("a".repeat(4))).toMatch(/5자에서 200자/);
    expect(keyProblem("a".repeat(201))).toMatch(/5자에서 200자/);
    expect(keyProblem("test key 123")).toMatch(/공백/);
    expect(keyProblem("test-key\n123")).toMatch(/공백/);
    expect(keyProblem("test-\u201ckey-123")).toMatch(/영문·숫자·기호가 아닌/);
    expect(keyProblem("test-키-1234567")).toMatch(/영문·숫자·기호가 아닌/);
    expect(keyProblem("test-key-\u0007123")).toMatch(/공백/);
  });
  it("never echoes the key", () => {
    expect(keyProblem("secret key")).not.toContain("secret");
  });
});

describe("llmErrorView", () => {
  it("maps the missing-config code to the key sentence with a settings action", () => {
    const s = llmErrorView("summarize", "UPSTAGE_API_KEY가 없습니다. .env.local에 넣거나", "llm_config");
    expect(s).toEqual({ text: "AI 키가 없어 요약할 수 없습니다. 설정에서 API 키를 등록하세요.", detail: "UPSTAGE_API_KEY가 없습니다. .env.local에 넣거나", settings: true });
    expect(llmErrorView("ask", "x", "llm_config").text).toBe("AI 키가 없어 답변할 수 없습니다. 설정에서 API 키를 등록하세요.");
  });
  it("keeps the other mappings and offers no settings action", () => {
    expect(llmErrorView("summarize", "x", "llm_local_only")).toMatchObject({ text: "로컬 전용 모드에서는 외부 AI 공급자를 쓸 수 없습니다.", settings: false });
    expect(llmErrorView("ask", "boom", null)).toEqual({ text: "답변을 받지 못했습니다", detail: "boom", settings: false });
  });
});

describe("서비스 표", () => {
  it("lists the choices by group with defaults; only custom has no default address", () => {
    expect(LLM_CHOICES).toEqual(["upstage", "openai", "claude", "gemini", "openrouter", "chatgpt", "ollama", "lmstudio", "custom"]);
    expect(choicesIn("local")).toEqual(["ollama", "lmstudio"]);
    expect(LLM_CHOICES.filter((p) => !defaultBaseUrl(p))).toEqual(["custom"]);
    expect(defaultBaseUrl("claude")).toBe("https://api.anthropic.com/v1");
    expect(defaultBaseUrl("gemini")).toBe("https://generativelanguage.googleapis.com/v1beta/openai");
    expect(defaultBaseUrl("custom")).toBe("");
    expect([defaultModel("upstage"), defaultModel("claude"), defaultModel("openai"), defaultModel("gemini"), defaultModel("custom")]).toEqual(["solar-pro4", "claude-sonnet-5-5", "", "gemini-flash-latest", ""]);
    expect(isLlmChoice(newServerId()) && !isLlmChoice("custom-A") && isLlmChoice("claude") && !isLlmChoice("gemma-local") && !isLlmChoice("../x")).toBe(true);
    for (const p of LLM_CHOICES) expect(providerNote(p)).toBeTruthy();
  });
  it("says where to get each key and what is sent, briefly", () => {
    expect(providerNote("claude")).toContain("console.anthropic.com");
    expect(PRIVACY_NOTE).toContain("노트 내용이 선택한 AI 공급자로 전송됩니다");
    expect(PRIVACY_NOTE).not.toMatch(/TRACTUS_/);
  });
});

describe("normalizeBaseUrl", () => {
  it("accepts http/https with a host and trims the trailing slash; empty means the default", () => {
    expect(normalizeBaseUrl("  https://gw.example.com/v1/ ")).toEqual({ url: "https://gw.example.com/v1" });
    expect(normalizeBaseUrl("http://localhost:11434/v1")).toEqual({ url: "http://localhost:11434/v1" });
    expect(normalizeBaseUrl("  ")).toEqual({ url: "" });
  });
  it("rejects other schemes, missing hosts, bad ports, spaces and account info without echoing them", () => {
    for (const bad of ["gw.example.com/v1", "ftp://x.com", "https://", "http://x.com:99999", "https://a b.com", "http://evil.com\\@localhost/"]) {
      expect(normalizeBaseUrl(bad), bad).toEqual({ problem: "공급자 주소는 http:// 또는 https://로 시작하는 올바른 주소여야 합니다." });
    }
    for (const bad of ["https://user:secret-pw@x.com/v1", "http://localhost@evil.com/v1"]) {
      const r = normalizeBaseUrl(bad);
      expect("problem" in r && r.problem).toMatch(/사용자 이름이나 비밀번호/);
      expect(JSON.stringify(r)).not.toContain("secret-pw");
    }
  });
});

describe("loopback and warnings", () => {
  it("compares the parsed host exactly", () => {
    for (const ok of ["http://localhost:11434/v1", "http://127.0.0.1", "http://[::1]:8080/v1", "http://LOCALHOST/x"]) expect(isLoopbackUrl(ok), ok).toBe(true);
    for (const bad of ["https://api.openai.com/v1", "http://localhost.evil.com", "http://127.0.0.1.evil.com", "http://evil.com/localhost", "http://[::2]/", "nope"]) expect(isLoopbackUrl(bad), bad).toBe(false);
  });
  it("warns for http only when the host is not this Mac", () => {
    expect(baseUrlWarning("http://localhost:11434/v1")).toBeNull();
    expect(baseUrlWarning("http://127.0.0.1:8080")).toBeNull();
    expect(baseUrlWarning("https://gw.example.com/v1")).toBeNull();
    expect(baseUrlWarning("http://gw.example.com/v1")).toBe(HTTP_WARNING);
    expect(baseUrlWarning("http://192.168.0.5:8000/v1")).toBe(HTTP_WARNING);
    expect(baseUrlWarning("")).toBeNull();
  });
});

describe("chatModels", () => {
  it("drops embedding, speech, image and video models but keeps chat ones", () => {
    const ids = ["gemini-3.8-flash", "gemini-flash-latest", "gemini-embedding-001", "gemini-2.5-flash-preview-tts", "imagen-4.0", "veo-3", "aqa", "solar-pro4", "solar-embedding-1-large-query"];
    expect(chatModels(ids)).toEqual(["gemini-3.8-flash", "gemini-flash-latest", "solar-pro4"]);
  });
  it("keeps everything when nothing looks like chat", () => {
    expect(chatModels(["text-embedding-3", "whisper-1"])).toEqual(["text-embedding-3", "whisper-1"]);
  });
});

describe("formProblem", () => {
  const f = (provider: string, baseUrl = "", model = "") => ({ provider, baseUrl, model });
  it("needs an AI model name only where there is no default", () => {
    expect(formProblem(f("upstage"))).toBeNull();
    expect(formProblem(f("claude", defaultBaseUrl("claude")))).toBeNull();
    expect(formProblem(f("openai"))).toBe("AI 모델 이름을 입력하세요.");
    expect(formProblem(f("gemini", "", "  "))).toBeNull();
    expect(formProblem(f("openai", "", "  "))).toBe("AI 모델 이름을 입력하세요.");
    expect(formProblem(f("openai"), false)).toBeNull();
    expect(formProblem(f("custom", "", ""), false)).toBe("공급자 주소를 입력하세요.");
    expect(formProblem(f("openai", "", "gpt-x"))).toBeNull();
  });
  it("needs an address and a model for the custom service", () => {
    expect(formProblem(f("custom", "", "m"))).toBe("공급자 주소를 입력하세요.");
    expect(formProblem(f("custom", "https://gw.example.com/v1"))).toBe("AI 모델 이름을 입력하세요.");
    expect(formProblem(f("custom", "https://gw.example.com/v1", "m"))).toBeNull();
  });
  it("rejects a bad address, a bad model name and an unknown service", () => {
    expect(formProblem(f("openai", "ftp://x", "m"))).toMatch(/http:\/\/ 또는 https:\/\//);
    expect(formProblem(f("openai", "", "my model"))).toMatch(/공백/);
    expect(formProblem(f("openai", "", "a".repeat(201)))).toMatch(/200자/);
    expect(formProblem(f("nope", "", "m"))).toBe("알 수 없는 AI 공급자입니다: nope");
  });
});

describe("saving and showing the form", () => {
  it("stores empty when the address or model equals the service default", () => {
    expect(toStored({ provider: "claude", baseUrl: "https://api.anthropic.com/v1", model: "claude-sonnet-5-5" })).toEqual({ baseUrl: "", model: "" });
    expect(toStored({ provider: "claude", baseUrl: "https://api.anthropic.com/v1/", model: " claude-x " })).toEqual({ baseUrl: "", model: "claude-x" });
    expect(toStored({ provider: "openai", baseUrl: "https://gw.example.com/v1/", model: "gpt-x" })).toEqual({ baseUrl: "https://gw.example.com/v1", model: "gpt-x" });
    expect(toStored({ provider: "custom", baseUrl: "http://localhost:11434/v1", model: "llama", name: " 사내 " })).toEqual({ baseUrl: "http://localhost:11434/v1", model: "llama", name: "사내" });
  });
  it("prefills the default address but leaves the model empty so the placeholder shows its default", () => {
    expect(toForm("claude", "", "")).toEqual({ provider: "claude", baseUrl: "https://api.anthropic.com/v1", model: "" });
    expect(toForm("openai", "https://gw.example.com/v1", "gpt-x")).toEqual({ provider: "openai", baseUrl: "https://gw.example.com/v1", model: "gpt-x" });
    expect(toForm("gemini", "", "")).toEqual({ provider: "gemini", baseUrl: PROVIDERS.gemini.url, model: "" });
    expect(toForm("custom", "", "")).toEqual({ provider: "custom", baseUrl: "", model: "" });
  });
  it("round-trips: what is stored comes back as the same form", () => {
    const form = { provider: "claude", baseUrl: "https://api.anthropic.com/v1", model: "" };
    const s = toStored(form);
    expect(toForm("claude", s.baseUrl, s.model)).toEqual(form);
  });
});

describe("keyReady and summaries", () => {
  it("needs a saved key, except for the custom service on this Mac", () => {
    expect(keyReady("claude", "", false)).toBe(false);
    expect(keyReady("claude", "", true)).toBe(true);
    expect(keyReady("custom", "http://localhost:11434/v1", false)).toBe(true);
    expect(keyReady("custom", "https://gw.example.com/v1", false)).toBe(false);
    expect(keyReady("openai", "http://localhost:11434/v1", false)).toBe(false);
    expect(keyReady("ollama", "", false)).toBe(true);
  });
  it("words the test result", () => {
    expect(testOkText({ host: "api.anthropic.com", latency_ms: 412 })).toBe("연결되었습니다 (api.anthropic.com, 412ms)");
    expect(testOkText({ host: null, latency_ms: null })).toBe("연결되었습니다");
    expect(testOkText({ host: "generativelanguage.googleapis.com", latency_ms: 800, empty: true })).toBe("응답을 받았습니다 (generativelanguage.googleapis.com, 800ms)");
  });
});

describe("new error codes", () => {
  const sentences: Record<string, string> = {
    llm_auth: "API 키가 맞지 않거나 사용 권한이 없습니다. 설정에서 키를 확인하세요.",
    llm_rate: "AI 공급자의 사용량 한도를 넘었거나 요청이 몰렸습니다. 잠시 후 다시 시도하세요.",
    llm_model: "AI 모델을 찾을 수 없습니다. 설정에서 AI 모델 이름과 공급자 주소를 확인하거나, ‘AI 모델 목록 불러오기’로 쓸 수 있는 이름을 고르세요.",
    llm_busy: "AI 공급자가 바쁩니다. 잠시 뒤 다시 시도하세요.",
    llm_context: "대화 내용이 너무 길어 AI가 처리하지 못했습니다. 더 큰 AI 모델을 쓰거나 질문 범위를 줄여 보세요.",
    llm_conn: "AI 공급자에 연결하지 못했습니다. 인터넷 연결과 공급자 주소를 확인하세요.",
    llm_api: "AI 공급자에서 오류가 났습니다. 잠시 후 다시 시도하세요.",
  };
  it("maps every code to a sentence and keeps the core text as details", () => {
    for (const [code, text] of Object.entries(sentences)) {
      expect(errorView("api.example.com HTTP 500", code, "x")).toEqual({ text, detail: "api.example.com HTTP 500" });
      expect(llmErrorView("summarize", "d", code).text).toBe(text);
    }
  });
  it("offers 설정 열기 where the fix is in the settings (key, AI model) and not for transient errors", () => {
    for (const code of ["llm_config", "llm_auth", "llm_model"]) expect(llmErrorView("ask", "d", code).settings, code).toBe(true);
    for (const code of ["llm_rate", "llm_busy", "llm_conn", "llm_context", "llm_api", "llm_invalid", "llm_local_only"]) expect(llmErrorView("ask", "d", code).settings, code).toBe(false);
  });
  it("never names a service in the missing-key sentence and only shows the chosen provider when passed", () => {
    expect(llmErrorView("summarize", "x", "llm_config").text).not.toMatch(/Upstage|OpenAI|Claude|Gemini/);
    expect(llmErrorView("summarize", "x", "llm_config", "Claude").text).not.toMatch(/Upstage|OpenAI|Claude|Gemini/);
    expect(llmErrorView("ask", "x", "llm_auth").text).not.toMatch(/Upstage/);
    const withClaude = llmErrorView("ask", "x", "llm_auth", "Claude").text;
    expect(withClaude).toContain("AI 공급자: Claude");
    expect(withClaude).not.toMatch(/Upstage|OpenAI|Gemini/);
  });
});

describe("providerDisplayName and provider error attribution", () => {
  it("formats standard providers and includes host for custom", () => {
    expect(providerDisplayName("claude")).toBe("Claude");
    expect(providerDisplayName("custom", "http://127.0.0.1:8317/v1")).toBe("직접 입력 · 127.0.0.1:8317");
    expect(providerDisplayName("custom", "", "gw.example.com")).toBe("직접 입력 · gw.example.com");
    expect(providerDisplayName("custom", "")).toBe("직접 입력");
    expect(providerDisplayName("custom-1", "https://gw.example.com/v1")).toBe("직접 입력 · gw.example.com");
    expect(providerDisplayName("custom-1", "https://gw.example.com/v1", null, "사내 서버")).toBe("사내 서버");
    expect(providerDisplayName(null)).toBeNull();
  });

  it("appends provider info only for provider-related error codes", () => {
    for (const code of PROVIDER_ERROR_CODES) {
      expect(llmErrorView("polish", "d", code, "직접 입력 · 127.0.0.1:8317").text, code).toContain("(AI 공급자: 직접 입력 · 127.0.0.1:8317)");
    }
    for (const code of ["llm_config", "llm_context", "llm_invalid", "llm_local_only", null]) {
      expect(llmErrorView("polish", "d", code, "Claude").text, String(code)).not.toContain("AI 공급자:");
    }
  });
});

describe("요약·질문마다 서비스 고르기", () => {
  it("uses the remembered service only while it is still registered, otherwise the default", () => {
    expect(pickService(["upstage", "gemini"], "upstage", "gemini")).toBe("gemini");
    expect(pickService(["upstage", "gemini"], "upstage", "claude")).toBe("upstage");
    expect(pickService(["upstage", "gemini"], "upstage", null)).toBe("upstage");
  });
  it("shows the dropdown only for two or more registered services, and not when the environment decides", () => {
    expect(showServicePicker(["upstage"], false)).toBe(false);
    expect(showServicePicker([], false)).toBe(false);
    expect(showServicePicker(["upstage", "gemini"], false)).toBe(true);
    expect(showServicePicker(["upstage", "gemini"], true)).toBe(false);
  });
  it("remembers the choice per feature and survives a missing localStorage", () => {
    const store = new Map<string, string>();
    vi.stubGlobal("localStorage", { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v) });
    writeChoice("summary", "gemini");
    expect([readChoice("summary"), readChoice("ask")]).toEqual(["gemini", null]);
    vi.stubGlobal("localStorage", {
      getItem: () => {
        throw new Error("blocked");
      },
      setItem: () => {
        throw new Error("blocked");
      },
    });
    expect(readChoice("summary")).toBeNull();
    expect(() => writeChoice("ask", "claude")).not.toThrow();
    vi.unstubAllGlobals();
  });
});

describe("스마트 검색 엔진", () => {
  it("explains reindexing before switching local embedding engines, in product words", () => {
    expect(EMBED_CONFIRM.body).toContain("스마트 검색 정보를 새 엔진으로 다시 만듭니다");
    expect(EMBED_LABEL).toBe("스마트 검색 엔진");
    expect(EMBED_OPTIONS.kure).toContain("KURE-v3");
    expect(EMBED_OPTIONS.qwen).toContain("Qwen3-Embedding");
  });
});
