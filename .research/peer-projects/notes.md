# 四仓业务形态互学（2026-11-30）

> 用户裁定四仓互相学习：pve-mcp（虚拟机编排远程 API 运维）、vuln-db（数据库重运营事务）、mcp2cli（MCP 转命令工具）、quake-mcp（外部数据源接入）。本文是 pve-mcp 视角的形态矩阵与吸收候选。

## 四仓形态矩阵

| 维度 | **pve-mcp** | **vuln-db** | **mcp2cli** | **quake-mcp** |
| --- | --- | --- | --- | --- |
| 业务形态 | 虚拟机编排的远程 API 运维服务 | 数据库的重运营事务逻辑服务 | 远程 MCP 服务→命令工具转换层 | 外部数据源接入（付费 API 客户端集中器） |
| 消费面 | 本地 MCP stdio + 远程 MCP HTTP（双模式标杆） | 远程 MCP + 远程 HTTP API + 客户端 SDK（双语言）+ mcp2cli | 带 daemon 守护的 MCP 命令工具 | 完整 CLI（本地直连/远程透传）+ 本地 stdio MCP + 远程 HTTP MCP（四形态） |
| 语言/栈 | Rust workspace | Rust 生产 + Python 对照 + 双语言 SDK | Rust（上游 fork，Windows 支持） | Bun + incur + zod（TypeScript） |
| 部署 | 双模式：本地二进制（install/update 自更新）/ Docker 容器（GHCR + watchtower） | Docker 服务端 + MCP 同镜像；Airflow 编排独立仓 | 单二进制 + daemon（Windows named pipe） | 单文件二进制（9 平台）+ compose |
| 数据面 | 无自有数据（透传 PVE 状态） | 铜银金三层 SQLite + FTS5 + 写账本 + 签名链 | 无（转换层） | 缓存 A 层 + 归档 B 层（bun:sqlite 按月资产）+ Parquet 导出 |
| MCP 的角色 | 唯一语义消费面 | agent 语义消费面（与 HTTP API 并列双协议） | 被转换的协议源 | 三面同源之一（命令注册表单一来源派生） |
| 自更新 | `pve-mcp update`（release 工件 + sha256 + 成对回滚）+ watchtower 容器自跟随 | 镜像更新 | — | release 二进制下载 |
| 开发体系 | loop × graph（system-lint 11 + system-graph + ADR + hooks） | 拆仓裁定 + 依赖单向 | fork 改动清单表 + loop × graph 同款 | **loop × graph 最完整形态**（lint 含命令注册表↔入口一致性 / TTL 覆盖 / CHANGELOG 版本同步 / ADR 账；坑史 5 条含 HEALTHCHECK 副作用实弹） |

## 互学吸收候选（pve-mcp 视角，待裁定）

| # | 候选 | 来源 | 价值 | 成本 |
| --- | --- | --- | --- | --- |
| 1 | **`--llms` 自省面**：命令/工具树输出 agent 手册（LLM 可读速查面） | quake-mcp | MCP 工具描述已够，但 CLI 动词无单一速查面；agent 切换消费形态时一屏全览 | 低（`pve-cli --llms` 或 `pve-mcp llms`，命令树静态派生） |
| 2 | **三面同源（CLI 与 MCP 工具注册表单一来源）** | quake-mcp | pve-mcp 现状：CLI 动词手写在 main.rs、MCP 工具手写在 mcp.rs，两处平行维护（agent-exec 补漏正是该缝） | 中（抽注册表宏/表结构，双面派生）；1:1 承诺从纪律变结构 |
| 3 | **`doctor` 环境体检命令** | quake-mcp | config/token/网络/daemon/容器五点离线体检（`--net` 免费探活用 /version）；远程模式排障一键化 | 低（复用 config load + ping + healthz probe） |
| 4 | **CHANGELOG 版本同步 lint**（CHANGELOG 头节版本 == Cargo.toml version） | quake-mcp system-lint | v0.2.4 封版时版本对齐靠人眼；红则拦 | 低（system-lint +1 检查） |
| 5 | **`--json` 调试信封**（CLI 动词已有；扩 MCP 工具的机器形一致性审计） | quake-mcp | 已有 `--json`，缺的是 lint 断言两形不漂移 | 低-中 |
| 6 | **Healthcheck 子进程副作用防护** | quake-mcp 坑史 5 | pve-mcp 的 http-probe 同为 HEALTHCHECK 起子进程——当前无模块域副作用（probe 独立进程纯读），暂无风险；记判例防将来 | 0（已安全，规则一行） |
| 7 | **数据面思路（缓存/归档层）** | quake-mcp / vuln-db | pve-mcp 是运维透传面，无自有数据——不适用。metrics rrddata 若要历史趋势可考虑落盘缓存，但属新方向 | 高（明确不吸收，除非新需求） |
| 8 | **双语言 SDK** | vuln-db | pve-mcp 消费者就是 agent（MCP）与人（CLI），无程序写面需求 | 不吸收（形态不符） |
| 9 | **`mcp2cli` 消费形态**（把 pve-mcp 远程 MCP 转命令工具供第三方 shell 用） | vuln-db 的 mcp2cli 模式 | vulnforge 的 pi 已经用 `pve-cli`（本地模式）打靶；远程 MCP + mcp2cli 可让**无 pve-cli 安装的机器**获得同能力 | 低验证成本（mcp2cli --url 指向 lan-linux 容器即通，现有 Bearer 已支持 headers 注入——正是本 fork 加的特性） |

## 快速验证（#9 当场可试 → 已复验 2026-12-01）

配置就位（`%APPDATA%/tsok/mcp2cli/config/configs/pve-mcp.yaml`，headers 注入 Bearer），`mcp2cli use pve-mcp` 切换。复验结果（mcp2cli v0.3.0，fork d9047a4）：

- `mcp2cli pve-mcp ls` → 17 工具全列（含 typed flags 从 MCP schema 派生）✓
- `mcp2cli pve-mcp cluster_status` / `vm_list` → 真数据 ✓
- `mcp2cli pve-mcp vm_agent_exec --vmid 106 --command echo --args recheck --arg-json confirm=true` → `exitcode 0, out "recheck"` ✓（写面经 token ACL 也通）
- hint 面透传 ✓（storage_list / snapshot_list 的 ACL hint 原样到达 CLI 消费者）
- **用法要点**：标量参数走原生 flags（`--vmid 106`）；布尔须经 `--arg-json confirm=true`（`--confirm true` 会以 string 到达，反序列化拒——类型保真设计）
- **注意**：`help` 不是全局命令（要先 `use <name>`），两态命令 = `mcp2cli <config> <tool> [flags]`

## 引用

- quake-mcp：`D:/quake-mcp/CLAUDE.md`（四形态/三面同源/缓存归档/坑史5）；`README.md`（形态表）
- vuln-db(-server)：`README.md`（铜银金三层/三类消费者两协议/拆仓裁定/依赖单向）
- mcp2cli：`README.md` + `CLAUDE.md`（fork 定位/headers 注入/验证纪律）
