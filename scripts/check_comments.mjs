import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, extname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const ts = createRequire(join(ROOT, "app/package.json"))("typescript");

const SKIP = /^site\/tact\.js$|\.lock$|lock\.yaml$|^app\/src-tauri\/gen\//;
const SCRIPT = new Set([".ts", ".tsx", ".js", ".mjs"]);
const CLIKE = new Set([".rs", ".swift", ".m", ".h", ".css"]);
const HASH = new Set([".sh", ".py", ".yml", ".yaml", ".toml"]);
const MARKUP = new Set([".html", ".plist"]);

const DIRECTIVE = /^\s*(@vitest-environment|@ts-|eslint-|swift-tools-version|noqa\b|shellcheck |type: ignore|\/\s*<reference)/;
const EXEMPT = /\b(words-ok|i18n-ok)\b/;
const REASON = /^\s*(SAFETY|Quirk|Source): \S/;
const HISTORY = /\b20\d\d-\d\d|\b20\d\d년|\bv\d+\.\d+|(^|[\s(])#\d+\b/;

function scriptComments(text, file) {
  const source = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, file.endsWith("x") ? ts.ScriptKind.TSX : undefined);
  const found = new Map();
  const add = (range, shell) => {
    const block = range.kind === ts.SyntaxKind.MultiLineCommentTrivia;
    found.set(range.pos, { start: range.pos, end: range.end, body: text.slice(range.pos + 2, block ? range.end - 2 : range.end), shell });
  };
  const visit = (node) => {
    if (node.kind >= ts.SyntaxKind.FirstJSDocNode && node.kind <= ts.SyntaxKind.LastJSDocNode) return;
    const children = node.getChildren(source);
    if (children.length === 0 && node.kind !== ts.SyntaxKind.JsxText) {
      const shell = node.kind === ts.SyntaxKind.CloseBraceToken && ts.isJsxExpression(node.parent) && !node.parent.expression ? [node.parent.getStart(source), node.parent.end] : null;
      for (const range of [...(ts.getTrailingCommentRanges(text, node.pos) ?? []), ...(ts.getLeadingCommentRanges(text, node.pos) ?? [])])
        if (range.end <= node.getStart(source)) add(range, shell);
    }
    children.forEach(visit);
  };
  visit(source);
  return [...found.values()].sort((a, b) => a.start - b.start);
}

function clikeComments(text, ext) {
  const found = [];
  const rust = ext === ".rs";
  const swift = ext === ".swift";
  const nested = rust || swift;
  let i = 0;
  const string = () => {
    const raw = swift ? /#*/y : /(?:)/y;
    raw.lastIndex = i;
    const hashes = raw.exec(text)[0];
    const quote = text.startsWith('"""', i + hashes.length) && swift ? '"""' : '"';
    i += hashes.length + quote.length;
    while (i < text.length) {
      if (text.startsWith(quote + hashes, i)) return void (i += quote.length + hashes.length);
      if (text.startsWith("\\" + hashes, i)) {
        i += 1 + hashes.length;
        if (swift && text[i] === "(") code(")");
        else i++;
      } else i++;
    }
  };
  const code = (until) => {
    let depth = 0;
    while (i < text.length) {
      const c = text[i];
      if (until) {
        if (c === "(") depth++;
        if (c === ")" && --depth === 0) return void i++;
      }
      const raw = rust && /(?<![\w])(?:b|c)?r(#*)"/y;
      if (raw) raw.lastIndex = i;
      const open = raw && raw.exec(text);
      if (open) {
        const close = text.indexOf('"' + open[1], i + open[0].length);
        i = close + 1 + open[1].length;
      } else if (c === '"' || (swift && /#+"/y.test(text.slice(i, i + 8)) && c === "#")) string();
      else if (c === "'" && rust) {
        const char = /'(?:\\(?:u\{[^}]*\}|x..|.)|[^\\'])'/uy;
        char.lastIndex = i;
        i += char.exec(text)?.[0].length ?? 1;
      } else if (c === "'" && !swift) {
        i++;
        while (i < text.length && text[i] !== "'") i += text[i] === "\\" ? 2 : 1;
        i++;
      } else if (text.startsWith("//", i) && ext !== ".css") {
        const end = text.indexOf("\n", i) < 0 ? text.length : text.indexOf("\n", i);
        found.push({ start: i, end, body: text.slice(i, end).replace(/^\/\/[/!]?/, "") });
        i = end;
      } else if (text.startsWith("/*", i)) {
        const start = i;
        let open = 1;
        i += 2;
        while (i < text.length && open) {
          if (nested && text.startsWith("/*", i)) (open++, (i += 2));
          else if (text.startsWith("*/", i)) (open--, (i += 2));
          else i++;
        }
        found.push({ start, end: i, body: text.slice(start + 2, i - 2) });
      } else if (ext === ".css" && /url\(/iy.test(text.slice(i, i + 4))) {
        i = text.indexOf(")", i) + 1;
      } else i++;
    }
  };
  code();
  return found;
}

function hashComments(text, ext) {
  const found = [];
  let offset = 0;
  let closing = null;
  for (const line of text.split("\n")) {
    const start = offset;
    offset += line.length + 1;
    if (closing) {
      if (closing.test(line)) closing = null;
      continue;
    }
    const heredoc = ext === ".sh" && /<<-?\s*['"]?([A-Za-z_]+)['"]?/.exec(line);
    if (heredoc) closing = new RegExp(`^\\s*${heredoc[1]}$`);
    const triple = (ext === ".py" || ext === ".toml") && /"""|'''/.exec(line);
    if (triple && line.split(triple[0]).length % 2 === 0) {
      closing = new RegExp(triple[0]);
      continue;
    }
    const at = /^\s*#(?!!)/.test(line) ? line.indexOf("#") : trailingHash(line);
    if (at < 0) continue;
    if (/uses:\s*\S+@[0-9a-f]{40}\s*$/.test(line.slice(0, at))) continue;
    found.push({ start: start + at, end: start + line.length, body: line.slice(at + 1) });
  }
  return found;
}

function trailingHash(line) {
  let quote = null;
  for (let i = 0; i < line.length; i++) {
    const c = line[i];
    if (c === "\\" && quote !== "'") i++;
    else if (quote) quote = c === quote ? null : quote;
    else if (c === '"' || c === "'") quote = c;
    else if (c === "#" && /\s/.test(line[i - 1] ?? "") && /[\s]/.test(line[i + 1] ?? " ")) return i;
  }
  return -1;
}

function markupComments(text) {
  return [...text.matchAll(/<!--([\s\S]*?)-->/g)].map((m) => ({ start: m.index, end: m.index + m[0].length, body: m[1] }));
}

export function comments(text, file) {
  const ext = extname(file) || (text.startsWith("#!") ? ".sh" : "");
  if (SCRIPT.has(ext)) return scriptComments(text, file);
  if (CLIKE.has(ext)) return clikeComments(text, ext);
  if (HASH.has(ext)) return hashComments(text, ext);
  if (MARKUP.has(ext)) return markupComments(text);
  return [];
}

export function problem(body) {
  if (DIRECTIVE.test(body)) return null;
  if (!EXEMPT.test(body) && !REASON.test(body)) return "comment";
  return HISTORY.test(body) ? "date, version or issue number in a comment" : null;
}

export function strip(text, file) {
  let out = text;
  for (const c of comments(text, file).filter((c) => problem(c.body)).reverse()) {
    let [start, end] = c.shell ?? [c.start, c.end];
    if (end > out.length) continue;
    const lineStart = out.lastIndexOf("\n", start - 1) + 1;
    const next = out.indexOf("\n", end);
    const lineEnd = next < 0 ? out.length : next;
    const before = out.slice(lineStart, start);
    const after = out.slice(end, lineEnd);
    if (!before.trim() && !after.trim()) {
      const above = out.slice(0, lineStart);
      let below = out.slice(lineEnd + 1);
      if (!above.trim() || /(^|\n)[ \t]*\n$/.test(above) || /[{([]\n$/.test(above)) below = below.replace(/^([ \t]*\n)+/, "");
      out = above + below;
    } else if (!after.trim()) out = out.slice(0, start).replace(/[ \t]+$/, "") + out.slice(lineEnd);
    else out = out.slice(0, start) + out.slice(end).replace(/^[ \t]+/, "");
  }
  return out;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const fix = process.argv.includes("--fix");
  const only = process.argv.slice(2).filter((a) => a !== "--fix");
  const files = execFileSync("git", ["ls-files", "--", ...only], { cwd: ROOT, encoding: "utf8" }).split("\n").filter((f) => f && !SKIP.test(f));
  let count = 0;
  for (const file of files) {
    const ext = extname(file);
    if (ext && ![SCRIPT, CLIKE, HASH, MARKUP].some((s) => s.has(ext))) continue;
    let text;
    try {
      text = readFileSync(join(ROOT, file), "utf8");
    } catch {
      continue;
    }
    if (fix) {
      const next = strip(text, file);
      if (next !== text) writeFileSync(join(ROOT, file), next);
      text = next;
    }
    for (const c of comments(text, file)) {
      const why = problem(c.body);
      if (!why) continue;
      count++;
      console.log(`${file}:${text.slice(0, c.start).split("\n").length}: ${why}: ${text.slice(c.start, c.end).split("\n")[0].slice(0, 100)}`);
    }
  }
  if (count) console.error(`\n${count} comment(s) break the "No code comments" rule in AGENTS.md. Run with --fix to remove them.`);
  process.exit(count ? 1 : 0);
}
