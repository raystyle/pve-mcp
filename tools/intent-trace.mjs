#!/usr/bin/env node
/**
 * Intent trace: reconstruct the per-file modification trajectory from a
 * session transcript. For every Edit/Write on a file, capture the nearest
 * preceding user prompt (the request driving the change) and the nearest
 * preceding assistant thinking block (the plan behind it), producing a
 * timeline of "why this file changed, when, and in which order".
 * Feeds the self-reflection quantified profile (step 1).
 *
 *   node tools/intent-trace.mjs .claude/sessions/<id>.jsonl [--limit N]
 *   node tools/intent-trace.mjs <id> [--limit N]        # short id expansion
 *
 * Output: per-file summary (edits, span, driving prompts) then the
 * chronological event stream (latest N, newest first).
 * Precedent: hvperv-harness tools/intent-trace.ts (JS port, no TS toolchain
 * needed in this repo).
 */
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dirname, "..");

function resolveTranscript(arg) {
  const candidates = [];
  if (arg.endsWith(".jsonl")) candidates.push(arg);
  candidates.push(join(".claude", "sessions", `${arg}.jsonl`));
  for (const c of candidates) {
    const p = c.includes(":") || c.startsWith("/") || c.startsWith("\\") ? c : join(ROOT, c);
    if (existsSync(p)) return p;
  }
  // Short id expansion against the sessions dir.
  const sessionsDir = join(ROOT, ".claude", "sessions");
  if (existsSync(sessionsDir)) {
    const hits = readdirSync(sessionsDir).filter((f) => f.startsWith(arg) && f.endsWith(".jsonl"));
    if (hits.length === 1) return join(sessionsDir, hits[0]);
    if (hits.length > 1) {
      console.error(`ambiguous id ${arg}: ${hits.join(", ")}`);
      process.exit(1);
    }
  }
  console.error(`transcript not found: ${arg}`);
  process.exit(1);
}

const NOISE_PREFIXES = ["<", "[Request", "[SYSTEM", "This session", "Base directory", "Stop hook", "The user sent", "Caveat:", "<command-", "<local-command"];

function textOf(content) {
  const result = { text: undefined, thinking: undefined, toolUses: [] };
  if (typeof content === "string") {
    result.text = content;
    return result;
  }
  if (!Array.isArray(content)) return result;
  for (const block of content) {
    if (block?.type === "text" && typeof block.text === "string") result.text = block.text;
    if (block?.type === "thinking") result.thinking = block.thinking ?? block.text;
    if (block?.type === "tool_use") result.toolUses.push({ name: block.name, input: block.input ?? {} });
  }
  return result;
}

function main() {
  const args = process.argv.slice(2);
  const limitIdx = args.indexOf("--limit");
  let limit = 15;
  if (limitIdx !== -1) {
    const v = Number(args[limitIdx + 1]);
    if (Number.isFinite(v) && v > 0) limit = v;
    args.splice(limitIdx, 2);
  }
  const path = resolveTranscript(args[0] ?? "");

  const lines = readFileSync(path, "utf8").split("\n");
  let lastUserPrompt = "";
  let lastThinking = "";
  const userPrompts = [];
  const events = [];
  let turnIndex = 0;

  for (const line of lines) {
    let e;
    try {
      e = JSON.parse(line);
    } catch {
      continue;
    }
    if (e.type === "user") {
      const { text, toolUses } = textOf(e.message?.content);
      const t = (text ?? "").trim();
      if (
        t &&
        !NOISE_PREFIXES.some((p) => t.startsWith(p)) &&
        !t.includes("tool_result") &&
        toolUses.length === 0
      ) {
        lastUserPrompt = t;
        userPrompts.push({ ts: e.timestamp ?? "", text: t.slice(0, 120) });
        turnIndex += 1;
      }
      continue;
    }
    if (e.type === "assistant") {
      const { thinking, toolUses } = textOf(e.message?.content);
      if (thinking) lastThinking = thinking;
      for (const u of toolUses) {
        if (u.name === "Edit" || u.name === "Write" || u.name === "NotebookEdit") {
          const file = u.input?.file_path ?? u.input?.path ?? "?";
          events.push({
            ts: e.timestamp ?? "",
            kind: u.name === "Write" ? "write" : "edit",
            file,
            prompt: lastUserPrompt,
            intent: (lastThinking ?? "").slice(0, 160),
            turn: turnIndex,
          });
        }
      }
    }
  }

  // Per-file summary
  const byFile = new Map();
  for (const ev of events) {
    if (!byFile.has(ev.file)) byFile.set(ev.file, { edits: 0, first: ev.ts, last: ev.ts, prompts: new Set() });
    const f = byFile.get(ev.file);
    f.edits += 1;
    f.last = ev.ts;
    if (ev.prompt) f.prompts.add(ev.prompt.slice(0, 80));
  }

  console.log(`file: ${path}`);
  console.log(`user prompts (real instructions): ${userPrompts.length}`);
  console.log(`file-touch events (Edit/Write): ${events.length}`);
  console.log(`distinct files: ${byFile.size}`);
  console.log(`\n== per-file summary (by touch count, desc) ==`);
  const sorted = [...byFile.entries()].sort((a, b) => b[1].edits - a[1].edits);
  for (const [file, f] of sorted) {
    const rel = file.replace(/^.*[\\/]repos[\\/]/, "");
    console.log(`  ${String(f.edits).padStart(3)}x  ${rel}`);
    for (const p of f.prompts) console.log(`        <- ${p.replace(/\s+/g, " ").slice(0, 76)}`);
  }
  console.log(`\n== latest ${Math.min(limit, events.length)} events (newest first) ==`);
  for (const ev of events.slice(-limit).reverse()) {
    const rel = ev.file.replace(/^.*[\\/]repos[\\/]/, "");
    console.log(`  ${ev.ts.slice(0, 19)}  [${ev.kind}] ${rel}`);
    console.log(`      prompt: ${ev.prompt.replace(/\s+/g, " ").slice(0, 90)}`);
  }
}

main();
