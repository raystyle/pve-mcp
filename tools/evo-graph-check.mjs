// CI-compatible subset of the evo graph gate (harness-call evo graph is
// local-only; this runs in CI with plain node). Validates .claude/evo.json
// structure and that every edge endpoint that names a repo path exists.
// Exit 1 on any violation.
import { readFileSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const evoPath = join(root, ".claude", "evo.json");
const evo = JSON.parse(readFileSync(evoPath, "utf8"));

const problems = [];
if (!Array.isArray(evo.edges) || evo.edges.length === 0) {
  problems.push("evo.json: edges array missing or empty");
} else {
  for (const [i, edge] of evo.edges.entries()) {
    if (!edge.src || !edge.dst) {
      problems.push(`edge ${i}: missing src/dst`);
      continue;
    }
    for (const endpoint of [edge.src, edge.dst]) {
      if (!existsSync(join(root, endpoint))) {
        problems.push(`edge ${i} (${endpoint}): path does not exist`);
      }
    }
  }
}

if (problems.length > 0) {
  for (const p of problems) console.error(`evo-graph: ${p}`);
  process.exit(1);
}
console.log(`evo-graph: ${evo.edges.length} edges, all endpoints present`);
