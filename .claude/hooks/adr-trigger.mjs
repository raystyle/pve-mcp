#!/usr/bin/env node
/**
 * Stop hook: ADR auto-trigger (the loop's decision-closure gate).
 *
 * At turn end, scan the recent window of user messages for "direction
 * decision" signals (定谳 / 不要… / 应该改为 / 以后一律 …). If signals exist
 * but .ad_records/ has not been touched since the newest signal, exit 2 to
 * bounce the model into the /adr flow (draft -> user confirms -> write).
 *
 * Guardrails: stop_hook_active (already a continuation) always passes; no
 * signal passes; ADR updated after the newest signal passes; parse failures
 * never block (exit 0).
 *
 * Input (stdin JSON): { stop_hook_active, transcript_path, ... }
 * Precedent: hvperv-harness .claude/hooks/adr-trigger.mjs.
 */
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dirname, "..");
const ADR_DIR = join(ROOT, ".ad_records");

// Direction-decision signals (user message body; keep precision high — plain
// "继续/看看" must not fire).
const SIGNAL_RE =
  /(定谳|就这么定|方案[AB]$|统一用|不需要了|放弃|以后一律|保持现状|应该改|改为|不要[硬随同再])/;

// System-injected prefixes (not real user instructions).
const NOISE_PREFIXES = ["<", "[Request", "[SYSTEM", "This session", "Base directory", "Stop hook", "The user sent", "Caveat:", "<command-", "<local-command"];

function main() {
  let raw = "";
  process.stdin.setEncoding("utf8");
  process.stdin.on("data", (c) => {
    raw += c;
  });
  process.stdin.on("end", () => {
    try {
      const input = JSON.parse(raw);
      if (input.stop_hook_active === true) process.exit(0);
      const tp = input.transcript_path;
      if (!tp || !existsSync(tp)) process.exit(0);

      // Recent window: last 400 lines (one turn's tail; scanning the whole
      // transcript is too heavy for large sessions).
      const lines = readFileSync(tp, "utf8").split("\n").slice(-400);
      let newestSignalTs = 0;
      let signalCount = 0;
      let lastSignalText = "";
      for (const line of lines) {
        let e;
        try {
          e = JSON.parse(line);
        } catch {
          continue;
        }
        if (e.type !== "user") continue;
        const c = e.message?.content;
        const txt =
          typeof c === "string"
            ? c
            : Array.isArray(c)
              ? c.filter((b) => b && b.type === "text").map((b) => b.text).join(" ")
              : "";
        const t = txt.trim();
        if (!t || NOISE_PREFIXES.some((p) => t.startsWith(p))) continue;
        if (SIGNAL_RE.test(t)) {
          signalCount += 1;
          lastSignalText = t.slice(0, 80).replace(/\s+/g, " ");
          const ts = Date.parse(e.timestamp ?? "");
          if (Number.isFinite(ts) && ts > newestSignalTs) newestSignalTs = ts;
        }
      }
      if (signalCount === 0) process.exit(0);

      // Has the ADR face moved after this batch of signals?
      let newestAdrM = 0;
      if (existsSync(ADR_DIR)) {
        for (const f of readdirSync(ADR_DIR)) {
          if (f.endsWith(".md")) {
            const m = statSync(join(ADR_DIR, f)).mtimeMs;
            if (m > newestAdrM) newestAdrM = m;
          }
        }
      }
      if (newestAdrM > newestSignalTs) process.exit(0); // already adjudicated

      // Un-ADR'd direction decisions -> bounce into /adr.
      console.error(
        `[adr-trigger] 检测到 ${signalCount} 条方向决定信号未 ADR 化（最近一条：「${lastSignalText}」）。` +
          "按 /adr 流程起草对应 ADR：起草 → 展示给用户确认 → 确认后写入 .ad_records/ 并同步索引。" +
          "若这些信号属于既有 ADR 的推进（非新方向），更新该 ADR 的进度状态节后即可收口。",
      );
      process.exit(2);
    } catch (err) {
      console.error(`[adr-trigger] ${err && err.message ? err.message : err}`);
      process.exit(0); // a broken trigger must never block the turn
    }
  });
}
main();
