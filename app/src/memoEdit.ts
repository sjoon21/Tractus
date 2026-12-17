export interface Edit {
  text: string;
  start: number;
  end: number;
}

const LIST = /^(\s*)(- \[[ xX]\] |[-*] |(\d+)\. )(.*)$/;
const CHECK = /^(\s*)- \[([ xX])\] /;

function lineAt(text: string, pos: number): { from: number; to: number; line: string } {
  const from = text.lastIndexOf("\n", pos - 1) + 1;
  const nl = text.indexOf("\n", pos);
  const to = nl < 0 ? text.length : nl;
  return { from, to, line: text.slice(from, to) };
}

export function continueList(text: string, start: number, end: number): Edit | null {
  if (start !== end) return null;
  const { from, line } = lineAt(text, start);
  const m = LIST.exec(line);
  if (!m || start - from < m[1].length + m[2].length) return null;
  const [, indent, marker, num, body] = m;
  if (!body.trim()) {
    const next = text.slice(0, from) + text.slice(from + indent.length + marker.length);
    return { text: next, start: from, end: from };
  }
  const nextMarker = num ? `${Number(num) + 1}. ` : marker.startsWith("- [") ? "- [ ] " : marker;
  const ins = `\n${indent}${nextMarker}`;
  return { text: text.slice(0, start) + ins + text.slice(end), start: start + ins.length, end: start + ins.length };
}

export function toggleCheck(text: string, start: number, end: number): Edit {
  const { from, line } = lineAt(text, start);
  const c = CHECK.exec(line);
  let next: string;
  let shift: number;
  if (c) {
    const at = from + c[1].length + 3;
    next = text.slice(0, at) + (c[2] === " " ? "x" : " ") + text.slice(at + 1);
    shift = 0;
  } else {
    const indent = /^\s*/.exec(line)![0];
    const bullet = /^[-*] /.test(line.slice(indent.length)) ? 2 : 0;
    const at = from + indent.length;
    next = text.slice(0, at) + "- [ ] " + text.slice(at + bullet);
    shift = 6 - bullet;
  }
  return { text: next, start: Math.max(from, start + shift), end: Math.max(from, end + shift) };
}

export function checkAtClick(text: string, pos: number): Edit | null {
  const { from, line } = lineAt(text, pos);
  const c = CHECK.exec(line);
  if (!c) return null;
  const box = from + c[1].length + 2;
  if (pos < box || pos > box + 3) return null;
  return toggleCheck(text, pos, pos);
}

export function wrapSelection(text: string, start: number, end: number, mark: "**" | "*"): Edit | null {
  if (start === end) return null;
  const inner = text.slice(start, end);
  const n = mark.length;
  const outside = text.slice(start - n, start) === mark && text.slice(end, end + n) === mark;
  const boldAround = mark === "*" && text.slice(start - 2, start) === "**" && text.slice(end, end + 2) === "**";
  if (outside && !boldAround) return { text: text.slice(0, start - n) + inner + text.slice(end + n), start: start - n, end: end - n };
  if (inner.startsWith(mark) && inner.endsWith(mark) && inner.length >= 2 * n && !(mark === "*" && inner.startsWith("**"))) {
    const bare = inner.slice(n, -n);
    return { text: text.slice(0, start) + bare + text.slice(end), start, end: start + bare.length };
  }
  return { text: text.slice(0, start) + mark + inner + mark + text.slice(end), start: start + n, end: end + n };
}

export const appendBlock = (body: string, block: string): string => (body.trim() ? `${body.trimEnd()}\n\n${block.trim()}\n` : `${block.trim()}\n`);
