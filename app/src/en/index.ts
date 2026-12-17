import type { Dict } from "../i18n";

const parts = import.meta.glob<{ default: Dict }>("./*.ts", { eager: true });

export const EN: Dict = Object.assign({}, ...Object.entries(parts).filter(([p]) => p !== "./index.ts").map(([, m]) => m.default));
