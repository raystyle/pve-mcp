# ADR-004 | Docker 封装 + 本地/远程双模式标杆

- 日期：2026-11-30
- 状态：已完成

## 需求

用户指令（2026-11-30）："我们的 pve-mcp 应该还要支持 docker 封装 mcp server，支持完整的免安装本地客户端模式。这样就不用每次部署担心本地二进制进程占用，分成本地模式和远程模式 2 种标杆。"（附 rmcp 远程 Streamable HTTP 先例研究）

子需求：

1. **Docker 封装**：官方镜像（多阶段构建）+ compose 模板；容器内 daemon+HTTP 桥一体运行
2. **远程模式（免安装客户端）**：Host（Claude Code 等）只填一个 HTTP URL 即接入，本地零安装零进程占用
3. **双模式标杆**：本地模式（stdio+daemon+CLI，v0.1.0 起形态）与远程模式（Docker + streamable HTTP + Bearer）并列为本仓两种部署标杆
4. **部署落点**：远程实例部署在 lan-linux（实验室 Docker 宿主），服务对象为 lan-pve 集群

## 进度状态

| 子需求 | 状态 | 证据 |
| --- | --- | --- |
| 1 Docker 封装 | ✅ | Dockerfile（chef 缓存 + trixie-slim + 非 root + 二进制 ENTRYPOINT）+ compose 模板 + /healthz + http-probe 动词 |
| 2 远程模式 | ✅ | 免安装客户端：Host 只填 URL + Bearer；initialize → tools/call cluster_status 真数据验收 |
| 3 双模式标杆 | ✅ | README 双模式标杆表 + 远程快速上手 |
| 4 lan-linux 部署 | ✅ | 容器 Up (healthy)；本机三仓 .mcp.json 全切远程；本机 pve 进程清零 |

首次部署四连坑（全部实测抓获并修复）：glibc 代际错配（rust:1.93=trixie vs bookworm）、/data 卷权限（非 root 建不了锁）、/data 持久化把旧容器锁带进新 PID 命名空间（探针 PID 碰撞 → 接管拒发）、rmcp allowed-hosts 拒裸 IP（disable_allowed_hosts，chroma 判例）。

运维闭环追加（2026-11-30）：scoped watchtower（watchtower-pve-mcp，label+名字过滤）每小时自动拉 GHCR 新镜像——发布线 tag → GHCR → 1 小时内容器自更新，无需登录宿主。坑：Docker 29.x 要求 API ≥1.40，watchtower 1.7.1 默认 client 1.25 → `--api-version 1.44` 显式指定。远程验收增补：vm_agent_exec 经 token 通道全通（privsep=1 需用户+token 两侧授 GuestAgentExec 角色，坑进 rust-dev.md）；storage_list 静默空带 ACL hint。

## 最终产物

| 产物 | 路径 |
| --- | --- |
| 镜像 | Dockerfile（多阶段 + 健康检查 + 非 root） |
| 编排 | compose.example.yaml + pve-mcp-container.toml.example |
| 探针 | /healthz 路由（Bearer 门外）+ `http-probe` 动词 |
| 远程实例 | lan-linux 容器 pve-mcp（Up healthy，http://192.168.88.12:8766/mcp） |
| 本机接入 | pve-mcp / herdr-ccoe / vulnforge 三仓 .mcp.json 远程形态 |

## 追加：四仓互学吸收裁定（2026-11-30）

- **需求**（用户指令）：四仓（pve-mcp / vuln-db / mcp2cli / quake-mcp）业务形态互学；研究落 `.research/peer-projects/notes.md`；用户裁定"除 7/8 外全部吸收"
- **吸收清单**（v0.2.5 候选）：
  1. `--llms` 自省面（quake-mcp 形态）
  2. **三面同源**：CLI 动词与 MCP 工具注册表单一来源，双面派生（agent-exec 补漏即此缝实证）
  3. `doctor` 体检命令（config/token/daemon/容器/网络）
  4. CHANGELOG↔Cargo.toml 版本同步 lint
  5. `--json` 双形不漂移 lint 断言
  6. Healthcheck 子进程副作用防护判例（规则一行，当前无风险）
  9. mcp2cli 消费形态（配置已就位：pve-mcp.yaml + use 路由验证 `cluster_status` 真数据；待 mcp2cli 稳定后复验）
- 不吸收：#7 数据面（透传运维面无自有数据）、#8 双语言 SDK（消费者是 agent+人，无程序写面）

## 是否满足需求

**满足**（2026-11-30 判定）：Docker 封装 + 免安装远程模式 + 双模式标杆全交付；本机全面切远程（零本地进程）；远程 MCP 实连（initialize → cluster_status 真数据）验收通过。
