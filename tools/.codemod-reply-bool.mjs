// One-shot codemod: reply["k"].as_bool().unwrap_or(false) ->
// reply_bool(&r, "k") in main.rs. Delete after running.
import { readFileSync, writeFileSync } from "node:fs";

const p = "crates/pve-server/src/main.rs";
let s = readFileSync(p, "utf8");
const re = /r\["([a-z_]+)"\]\s*\.as_bool\(\)\s*\.unwrap_or\(false\)/g;
const hits = (s.match(re) ?? []).length;
s = s.replace(re, (_m, key) => `reply_bool(&r, "${key}")`);
writeFileSync(p, s, "utf8");
console.log(`replaced ${hits} sites`);
