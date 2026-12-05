# .claude/ — 项目内 Claude 配置分工总纲

> 依据 Claude Code 官方机制（memory / skills / hooks / agents）与 vulnforge 先例（`D:/repos/vulnforge`），核心资产各司其职。**先例证据**：Claude Code issue #34132 官方确认 rules/CLAUDE.md 是 advisory-only（无强制机制），hooks 才是 enforced——"任何真正要紧的规则，从 rule 转成 hook"。

| 资产                       | 职责                                                                 | 写入者         | 载入时机            | 本仓内容                                                                    |
| -------------------------- | -------------------------------------------------------------------- | -------------- | ------------------- | --------------------------------------------------------------------------- |
| **`../CLAUDE.md`**（仓根） | 项目常驻上下文：定位 + 红线 + 资产导航，只放"每个会话都要知道的事实" | 人（用户定稿） | 每会话首载          | 项目定位 / 开发流程导航 / 纪律红线                                          |
| **`rules/*.md`**           | 路径域规则：只在对应对径的文件被触及时才载入（省上下文）             | 人             | 匹配 `paths` 时     | `rust-dev.md`（`crates/**` 等：Rust 开发规则）/ `adr-docs.md` / `skill-authoring.md` / `docs-style.md` |
| **`skills/<名>/`**         | 多步骤**过程**知识：按需载入（用户 `/` 调用或语义匹配），不常驻      | 人             | 调用时              | `precedent/` / `adr/` / `verify/` / `self-reflection/` / `pve-api/`       |
| **`memory/`**              | 会话性状态 + 学习指针（可含历史轨迹）                                | Claude（auto） | 每会话（首 200 行） | MEMORY.md 索引 + 各记忆文件                                                 |
| **`sessions/`**            | 会话归档：SessionEnd hook 镜像 transcript 到 `.claude/sessions/<id>.jsonl`（实体不进 git），INDEX.md 索引进 git | hook（auto）   | 会话结束            | 会话记录（可含轨迹）                                                        |
| **`plans/`**               | Plan Mode 落盘区（plansDirectory）；批准后归档 `.research/<feature>/plan-snapshot.md` | Claude         | 生成时              | 历史计划（可含轨迹）                                                        |
| **`state/`**               | 插件运行态缓存（statusline / hook 日志 / 版本探测），gitignored，永不手编 | 插件（auto）   | 运行时              | 会话级临时物                                                                |

辅助资产：

| 资产                | 职责                                                            | 写入者 | 本仓内容                                              |
| ------------------- | ---------------------------------------------------------------- | ------ | ----------------------------------------------------- |
| **`settings.json`** | 权限 allowlist + plansDirectory + 危险命令防线（`permissions.deny`，原生机制零 hook） | 人     | cargo/just/git 常规操作 allowlist + deny 列表    |
| **`evo.json`**      | 体系规则声明面：graph 边表（事实源 → 派生物）+ lint relations + flow 模板，`harness-call evo lint/graph` 消费 | 人     | 9 边 / 13 relations / gov flow                      |
| **`agents/reviewer.md`** | 独立审查代理定义（新上下文、代码+安全一体）                 | 人     | 审查流程 + PVE 证据分级                               |

确定性强制已全数归插件/原生机制，本仓不再养本地 hook 脚本：

- 危险命令拦截 = `settings.json` `permissions.deny`（Claude Code 原生）
- 会话归档 = harness-plugins config 插件 SessionEnd hook；补漏 `harness-call hook session-archive`
- 体系检查门 = `harness-call evo lint`（relations 全家：术语表、md 链接、ADR 结构、skills 形态、凭据红线等 13 类）；CI 子集 `node tools/evo-graph-check.mjs`（无 harness-call 环境跑结构+边存在性）
- 依赖图健康 = `harness-call evo graph`（STALE 归零验收；反向依赖 `harness-call evo graph deps <路径>`）

## 会话反哺闭环（loop × graph）

会话数据是体系进化的原料。**loop**（决策不落地不收口）与 **graph**（改事实源派生物必须回看）双面驱动：

1. **归档**：SessionEnd hook 镜像 transcript 到 `.claude/sessions/`（`PVE_MCP_SESSION_ARCHIVE=0` 可关）；进行中/漏归档会话用 `harness-call hook session-archive` 增量补（config 插件）
2. **决策闭环**：方向性决定落 `.ad_records/`（ADR），`/adr` 流程驱动
3. **分析**：用 `/self-reflection`（三源：transcript + git 轨迹 + 先例对照）提炼修正模式；`harness-call evo trace <id>.jsonl` 出逐文件修改轨迹画像（config 插件）
4. **晋级**：按 Miss→Rule 流程沉淀——出现 ≥2 次的模式进 rules/skill/lint；单次重大决定进 ADR；先例与证据进 `.research/`
5. **graph 验收**：`harness-call evo graph`——STALE 边 = 派生物滞后，逐条同步或裁定忽略；反向依赖查 `deps` 模式
