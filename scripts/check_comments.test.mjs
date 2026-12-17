import assert from "node:assert/strict";
import { test } from "node:test";
import { comments, problem, strip } from "./check_comments.mjs";

const bodies = (text, file) => comments(text, file).map((c) => c.body.trim());

test("comment markers inside strings are code", () => {
  assert.deepEqual(bodies('let a = "// no"; let b = r#"/* " no */"#; let c = \'"\'; // yes', "a.rs"), ["yes"]);
  assert.deepEqual(bodies("fn f<'a>(x: &'a str) {} /* a /* b */ c */", "a.rs"), ["a /* b */ c"]);
  assert.deepEqual(bodies('let a = "\\(f("// no"))" // yes', "a.swift"), ["yes"]);
  assert.deepEqual(bodies('const a = `//${"/*"}`; const r = /\\/\\/ no/; // yes', "a.ts"), ["yes"]);
  assert.deepEqual(bodies("a { background: url(http://x/y); } /* yes */", "a.css"), ["yes"]);
  assert.deepEqual(bodies('echo "${#a}" "# no" # yes', "a.sh"), ["yes"]);
  assert.deepEqual(bodies("cat <<EOF\n# no\nEOF\n# yes", "a.sh"), ["yes"]);
});

test("JSX text is not a comment and JSX comments are removed whole", () => {
  assert.equal(strip("const a = <p>https://x {/* gone */}</p>;", "a.tsx"), "const a = <p>https://x </p>;");
});

test("only directives and explained exceptions stay", () => {
  for (const ok of [" eslint-disable-next-line x", " SAFETY: valid handle", " Quirk: WebKit drops the click", " Source: mlx-audio (MIT)", " words-ok"]) assert.equal(problem(ok), null);
  for (const bad of [" explains the code", " TODO later", " MARK: - x"]) assert.equal(problem(bad), "comment");
});

test("allowed comments may not carry history", () => {
  for (const bad of [" Quirk: seen 2026-01-02", " Quirk: since v0.7.1", " Source: Yogurt (#23)"]) assert.match(problem(bad), /date, version or issue/);
});

test("removing a comment leaves no hole", () => {
  assert.equal(strip("//! head\n\nfn a() {\n    // why\n    b(); // c\n}\n", "a.rs"), "fn a() {\n    b();\n}\n");
});

test("version comments on pinned actions stay", () => {
  assert.deepEqual(bodies(`- uses: a/b@${"a".repeat(40)} # v1.2.3`, "a.yml"), []);
});
