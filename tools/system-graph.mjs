#!/usr/bin/env node
/**
 * system-graph: dev-system dependency graph (the graph face of the loop).
 *
 * Modes:
 *   node tools/system-graph.mjs deps <path-fragment>  # reverse deps: touching
 *                                                     # this file syncs which faces
 *   node tools/system-graph.mjs health                # whole-graph sync check
 *                                                     # (mtime comparison per edge)
 *
 * Edge semantics (fact source -> derived doc): after changing the source,
 * the derived side must be re-checked. Precedent: hvperv-harness system-graph.
 */
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dirname, "..");

/**
 * Dependency edges: changed [src] -> re-check [dst].
 * `ignore` records an adjudicated exemption (with reason), so a STALE signal
 * the system has already ruled on does not reopen every health run.
 */
const EDGES = [
  // Dev-system core
  { src: "REVIEW.md", dst: ".claude/agents/reviewer.md", why: "reviewer 引用正本三档分级" },
  { src: "REVIEW.md", dst: ".claude/rules", why: "规则条目与正本档位互链" },
  { src: ".claude/rules/skill-authoring.md", dst: ".claude/skills", why: "skill 标准形正本" },
  { src: ".claude/settings.json", dst: ".claude/hooks", why: "hook 挂点与实现文件对应（lint hook-shape 已管存在性，mtime 管内容滞后）" },
  { src: ".claude/hooks", dst: "tools/archive-sessions.mjs", why: "hook 归档契约（全量复制）与手动面（增量）同步演进" },
  // Code -> docs
  { src: "crates/pve-server/src/mcp.rs", dst: "README.md", why: "MCP 工具面增减 → README 工具表", ignore: "lint tool-surface-parity 是真闸门（红即拦）；mtime 只测传输层内改的工具面错觉（3ee5015 判例）" },
  { src: "crates/pve-core/src/config.rs", dst: "pve-mcp.toml.example", why: "配置字段增减 → 示例（lint config-example-sync 管 example↔struct；此边管 struct 滞后）" },
  { src: "pve-mcp.toml.example", dst: "README.md", why: "示例字段变更 → README 配置节" },
  { src: "crates", dst: ".claude/rules/rust-dev.md", why: "新踩坑进战史坑表（坑表只增不减）", ignore: "坑表增行由真踩坑驱动（自省第 4 步裁定），非任何 crates 变更；mtime 对此过敏（测试新增也触发）" },
  // Process assets
  { src: "tools/system-lint.mjs", dst: "justfile", why: "检查面增减 → gate recipe 说明", ignore: "lint gate-docs-alignment 已双向对齐 recipe 名，mtime 语义冗余" },
  { src: ".ad_records", dst: "CLAUDE.md", why: "ADR 进度演进 → 当前状态节", ignore: "CLAUDE.md 状态节是人工摘要非镜像，ADR 状态变化在自省第 4 步裁定，mtime 判据失真" },
  { src: ".claude/skills", dst: ".claude/README.md", why: "skill 域增减 → 资产分工表行" },
  { src: ".claude/sessions/INDEX.md", dst: "tools/archive-sessions.mjs", why: "索引行格式（列序）是两写入方的共同契约" },
];

function gitTime(rel) {
  try {
    const out = execFileSync("git", ["log", "-1", "--format=%ct", "--", rel], { cwd: ROOT, encoding: "utf8" }).trim();
    return out ? Number(out) * 1000 : 0;
  } catch {
    return 0;
  }
}

function mtimeOf(rel) {
  const p = join(ROOT, rel);
  if (!existsSync(p)) return 0;
  const st = statSync(p);
  // Both sides get max(mtime, git time): a clean checkout resets mtimes to
  // clone time (blindness), and a same-commit src/dir vs dst/file pair with
  // yesterday-mtime dst would flag false STALE when only the src side took
  // the git-time fallback. Taking the max on BOTH sides keeps one side's
  // fallback from manufacturing an edge violation on the other.
  let newest = st.mtimeMs;
  if (st.isDirectory()) {
    const walk = (d) => {
      let entries;
      try {
        entries = readdirSync(d, { withFileTypes: true });
      } catch {
        return;
      }
      for (const e of entries) {
        if (e.name === ".git") continue;
        const full = join(d, e.name);
        try {
          if (e.isDirectory()) walk(full);
          else {
            const m = statSync(full).mtimeMs;
            if (m > newest) newest = m;
          }
        } catch {
          // unreadable entry — skip
        }
      }
    };
    walk(p);
  }
  return Math.max(newest, gitTime(rel));
}

function main() {
  const mode = process.argv[2] ?? "health";
  const target = process.argv[3];

  if (mode === "deps") {
    if (!target) {
      console.error("usage: system-graph deps <路径片段>");
      process.exit(1);
    }
    const hits = EDGES.filter((e) => e.src.includes(target) || e.dst.includes(target));
    if (hits.length === 0) {
      console.log(`无依赖边涉及 ${target}`);
      return;
    }
    console.log(`依赖边（改一侧要看另一侧）涉及「${target}」:`);
    for (const e of hits) {
      const srcT = mtimeOf(e.src);
      const dstT = mtimeOf(e.dst);
      const stale = srcT > dstT ? "  <- DST 可能滞后（检查是否要同步）" : "";
      console.log(`  ${e.src}  ->  ${e.dst}  (${e.why})${stale}`);
    }
    return;
  }

  if (mode !== "health") {
    console.error("usage: system-graph [health] | deps <路径片段>");
    process.exit(1);
  }

  console.log(`体系依赖图 health（边数 ${EDGES.length}）:`);
  let staleCount = 0;
  let ignored = 0;
  let missing = 0;
  for (const e of EDGES) {
    if (e.ignore) {
      ignored += 1;
      console.log(`  IG    ${e.src} -> ${e.dst}  (${e.why}; 裁定: ${e.ignore})`);
      continue;
    }
    const srcT = mtimeOf(e.src);
    const dstT = mtimeOf(e.dst);
    if (!srcT || !dstT) {
      missing += 1;
      console.log(`  MISS  ${e.src} -> ${e.dst}  (${e.why}) —— 侧缺失`);
      continue;
    }
    // Same-session second-level mtime gaps are not staleness (same noise
    // window as the lint nav-staleness precedent).
    const NOISE_MS = 10 * 60 * 1000;
    const ok = dstT >= srcT - NOISE_MS;
    if (!ok) staleCount += 1;
    console.log(`  ${ok ? "OK   " : "STALE"} ${e.src} -> ${e.dst}  (${e.why})`);
  }
  const tail =
    staleCount === 0
      ? "\n全图同步：0 未裁定 STALE"
      : `\n${staleCount} 条边 STALE 未裁定——逐条处理（同步派生物，或 ignore 带理由归档裁定）`;
  console.log(tail + (ignored ? `（另 ${ignored} 条已裁定忽略）` : "") + (missing ? `（${missing} 条侧缺失）` : ""));
}

main();
