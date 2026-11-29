// One-shot codemod: params.get("x").and_then(|v| v.as_bool()) ->
// param_bool(&params, "x") in daemon.rs (clippy disallowed-methods
// exemption centralization). Delete after running.
import { readFileSync, writeFileSync } from "node:fs";

const p = "crates/pve-server/src/daemon.rs";
let s = readFileSync(p, "utf8");
const re =
  /params\s*\.get\("([a-z_]+)"\)\s*\.and_then\(\|v\| v\.as_bool\(\)\)/g;
const before = s;
s = s.replace(re, (_m, key) => `param_bool(&params, "${key}")`);
writeFileSync(p, s, "utf8");
const hits = (before.match(re) ?? []).length;
console.log(`replaced ${hits} sites`);
