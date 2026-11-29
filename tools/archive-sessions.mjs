#!/usr/bin/env node
/**
 * Manual/batch session archiving: incrementally mirror every transcript in
 * ~/.claude/projects/D--repos-pve-mcp/ into .claude/sessions/ (byte-offset
 * cursor). The SessionEnd hook only fires when a session truly ends —
 * in-progress and crashed sessions are caught here.
 *
 *   node tools/archive-sessions.mjs          # incremental mirror
 *   node tools/archive-sessions.mjs --list   # status only
 *
 * INDEX.md rows stay the hook's job (deduped by short id — one row per
 * session, not per session end); this tool mirrors bodies only, so repeated
 * runs never duplicate index rows. Row format is a shared contract with the
 * hook (see the system-graph edge on this file).
 * Precedent: hvperv-harness tools/archive-sessions.mjs (same contract).
 */
import { appendFileSync, copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dirname, "..");
const HOME = process.env.USERPROFILE ?? process.env.HOME;
const PROJ = join(HOME, ".claude", "projects", "D--repos-pve-mcp");
const DEST = join(ROOT, ".claude", "sessions");

function main() {
  const listOnly = process.argv.includes("--list");
  if (!existsSync(PROJ)) {
    console.error(`no project dir: ${PROJ}`);
    process.exit(1);
  }
  mkdirSync(DEST, { recursive: true });
  const rows = [];
  for (const f of readdirSync(PROJ)) {
    if (!f.endsWith(".jsonl")) continue;
    const src = join(PROJ, f);
    const sid = f.replace(/\.jsonl$/, "");
    const dst = join(DEST, `${sid}.jsonl`);
    const srcSize = statSync(src).size;
    let archived = 0;
    let action = "";
    if (!existsSync(dst)) {
      if (!listOnly) copyFileSync(src, dst);
      archived = srcSize;
      action = "full-copy";
    } else {
      const dstSize = statSync(dst).size;
      archived = dstSize;
      if (srcSize > dstSize) {
        if (!listOnly) appendFileSync(dst, readFileSync(src).subarray(dstSize));
        action = `+${srcSize - dstSize}B`;
        archived = srcSize;
      } else if (srcSize < dstSize) {
        // Dest larger than source (hook full-copy raced ahead, or transcript
        // rotation): recopy from scratch is the only safe direction.
        if (!listOnly) copyFileSync(src, dst);
        action = "reset->recopy";
        archived = srcSize;
      } else {
        action = "up-to-date";
      }
    }
    rows.push({ sid, action, archived });
  }
  if (rows.length === 0) {
    console.log("no transcripts found");
    return;
  }
  const w = Math.max(...rows.map((r) => r.sid.length), 8);
  for (const r of rows) console.log(`${r.sid.padEnd(w)}  ${r.action.padEnd(14)} ${r.archived}B`);
  const pending = rows.filter((r) => r.action !== "up-to-date").length;
  console.log(pending === 0 ? "all up-to-date" : `${pending} session(s) ${listOnly ? "pending mirror" : "mirrored"}`);
}

main();
