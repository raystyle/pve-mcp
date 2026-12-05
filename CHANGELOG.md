# Changelog

本文件记录所有面向用户的变化。格式遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本语义遵循 [Semantic Versioning](https://semver.org/spec/v2.0.0.html)。

## [Unreleased]

## [0.2.7] — 2026-12-05

### Fixed

- **遥测 span 落库**：遥测开启时 OTLP filter 默认 `warn` 吃掉 info 级 `pve_mcp_admin_request`/`pve_mcp_tool_call` span（traces 面空数据的根因）——开启路径默认改 `info`（`RUST_LOG` 仍可覆盖），关闭路径保持 `warn`。三信号（trace/metrics/logs）现网全绿实收

### 部署运维

- **remote 容器拆栈自管**：ohmymcp 舰队 compose 退役，lan-linux 实例归本仓 compose（源 `deploy/lan-linux/compose.yml`，部署位 `~/srv/pve-mcp/`，config/.env 零迁移；cutover 判例同 openobserve）
- **遥测 org 独立分库**：OTLP endpoint `default` org → `pve_mcp` org（服务各自独立 org 裁定；`OTEL_RESOURCE_ATTRIBUTES` 加 `project=pve-mcp`）
- **watchtower 退役**：容器更新改宿主手动 `docker compose pull && up -d`；enable 标签从 compose 面清除

## [0.2.6] — 2026-12-02

### Added

- **fleet 遥测（OpenObserve，env 门控零开销）**：`OTEL_EXPORTER_OTLP_ENDPOINT` 未设即无网络行为；设后 daemon/stdio/http 三长驻形态上报 trace（工具调用 span）/metrics（`pve_mcp_admin_requests`/`pve_mcp_admin_errors` 计数器）/logs（tracing 桥）三信号；退出前 flush；`http-probe` 与一次性动词不初始化（HEALTHCHECK 纯读约束）
- CI 补 docker 构建冒烟 job（gh-mcp 先例：多阶段 Dockerfile 回归在 CI 期抓获，不留给发布线）

### 部署运维

- **release 流水线改造**：`v*` tag → 测试门（fmt/clippy/nextest/doc tests）先行，镜像推送依赖测试通过；GHCR 镜像改 metadata-action semver 标签（`0.2.6`/`0.2`/`0`/`latest`，编队 compose 钉 minor tag 用）+ buildx gha 缓存；amd64-only（arm64 待真实 arm64 宿主入编队再开，注明扩展路径）
- **挂载标准对齐（ohmymcp data-mount 标准）**：容器内 config 挂点 `/etc/pve-mcp/pve-mcp.toml` → `/config/pve-mcp.toml`（`PVE_MCP_CONFIG` 同步改）。**远程部署须与宿主 compose 同步切换**（镜像与挂载点锁步）；本仓无持久化状态，`/data` 保持容器内临时层（单实例锁跨容器持久化会被拒——标准豁免已录 ohmymcp data-mount.md）

## [0.2.5] — 2026-12-01

### Added

- **三面同源**（四仓互学吸收，quake-mcp 先例）：`tools/verb-map.json` 成为 MCP 工具 ↔ CLI 动词映射正本；system-lint 第 12 检查对拍 mcp.rs 与 main.rs 双面（工具/动词漂移即红——agent-exec 漏即此类）
- **CLI 动词补齐 9 个**：`cluster storage` / `cluster task` / `vm snapshot` / `vm metrics` / `vm agent` / `vm config` / `vm backup` / `vm firewall` / `vm exec`——CLI 与 MCP 16 工具真 1:1
- **`pve-mcp llms`**：verb-map 派生的 agent 速查面（一屏工具↔动词映射）
- **`pve-mcp doctor [--net]`**：环境五点体检（config/凭据种类/安全档/本地 daemon/远程容器 healthz，`--net` 免费探活 /version）
- system-lint 第 13 检查：CHANGELOG 版本 ↔ Cargo.toml 同步（红绿验证）

### 验证

- **mcp2cli 消费形态复验通过**（v0.3.0）：17 工具发现 + 读/写路由真数据 + hint 透传；标量走原生 flags、布尔走 `--arg-json`（类型保真）

## [0.2.4] — 2026-11-30

### Fixed

- **读面静默空 hint 全族补全**（200+空数组与真空集群不可辨的 ACL 面）：`storage_list`（Datastore.Audit）/ `backup list`（Datastore.Audit）/ `snapshot list`（VM.Audit，软提示——新客机本就常无快照）——远程 token 验收抓获 storage_list 后全族审计补齐

### 部署运维

- 容器自动跟随：scoped watchtower 每小时拉 GHCR 新镜像（label+名字过滤，Docker 29 需 `--api-version 1.44`）
- 远程 token 通道 `vm_agent_exec` 打通：privsep=1 token 权限 = 用户 ACL ∩ token ACL，两侧授 GuestAgentExec 角色（VM.Audit + VM.GuestAgent.Unrestricted，仅 /vms/106 作用域）

## [0.2.3] — 2026-11-30

### Added

- **Docker 远程模式**（ADR-004）：官方镜像（多阶段构建、非 root、健康检查）+ compose 模板；Host 只填一个 URL（`http://<host>:8766/mcp` + Bearer）即接入，本机零安装零进程；与本地模式并列双标杆
- `/healthz` 探针端点（Bearer 门外）+ `pve-mcp http-probe` 容器健康检查动词

### Fixed

- 容器化四坑（lan-linux 首次部署实测抓获）：运行时基镜像与构建级 glibc 代际错配（trixie 对齐）；`/data` 非 root 不可写导致 daemon 锁失败；`/data` 卷持久化把旧容器锁带进新 PID 命名空间（探针 PID 碰撞 → 接管拒发）；rmcp allowed-hosts 拒绝裸 IP 客户端（`disable_allowed_hosts`）
- Bearer 门误伤 `/healthz`：门改挂 MCP 子路由（chroma 判例的 merge 陷阱）

## [0.2.2] — 2026-11-30

### Added

- **release 工件自更新**：`pve-mcp update` 默认下载最新 GitHub release（sha256 校验通过才安装，失败自动回滚到旧对）——更新源是发布工件而非本地构建，结构上杜绝旧字节安装（rustup 同构）；`update --from <path>` 保留本地开发模式
- **`pve-cli vm agent-exec` 动词**：QGA exec 从 CLI 可用（CLI↔MCP 1:1 补漏）；dry-run 默认、`--confirm` 执行、`--no-wait` 返回 pid、`--args` 空格分词
- **`--version` 旗标**：pve-mcp 与 pve-cli 双面；update 安装后版本回读断言成对一致

### Changed

- **成对交换回滚**（self_update MoveAll 形态）：双文件先备份再提交，任一环节失败逆序恢复原对——安装位永不留半新半旧/缺一状态

## [0.2.1] — 2026-11-29

### Fixed

- **`vm_agent_exec` 永远 inconclusive（所有命令，含长命 sleep）**：PVE 9.2 `exec-status` 的 `exited` 是数字 1/0 非布尔，daemon 的 `as_bool()` 恒 false → 自己首读吞掉结果后盲目重试 → "PID does not exist" 10 次后报 inconclusive。同读第二坑：`out-data` 在 API 面是明文（QGA base64 已被 PVE 服务端解码）。修复 = 数字/布尔双形态解析 + 明文透传；真实验证：`echo` → `exitcode 0` + 正文输出

### Changed

- **QGA exec 边界类型化**（自省裁定：响应契约缺失是结构性根因）：`ExecStatus`/`ExecStart` 品牌类型进 `pve-core/api.rs`（`BoolOrNumber` 反序列化器）；契约测试解码真实集群样本（`test-support/fixtures/`）；mock 一律重放样本，禁手编响应形
- **clippy 封 `serde_json::Value::as_bool`**（workspace `disallowed-methods`）：PVE 布尔以 0/1 数字上网，即席 Value 探测是潜在契约 bug；自家参数经 `param_bool`/`reply_bool` 单点豁免
- 403 错误消息点名 QGA 写面权限（`VM.GuestAgent.Unrestricted`）与读面修复路径

## [0.2.0] — 2026-11-29

### Added

- **Streamable HTTP MCP 传输**（`pve-mcp http`，`/mcp` 端点）：stdio 之外的第二个 MCP 传输；stdio/HTTP 两入口均 `ensure_daemon` 先行，冷启动不落在 MCP initialize 内
- **`pve-mcp install` / `pve-mcp update`**：部署 mcp+cli 到用户应用目录（Windows `%LOCALAPPDATA%\pve-mcp`）并写 PATH（注册表 + 广播）；update 对运行中的 daemon 无伤（stop → 原子替换 → 重启）
- **loop × graph 开发体系闭环**：`tools/system-graph.mjs`（体系依赖图 health/deps）、ADR 方向决定 Stop hook、会话增量归档与意图轨迹分析工具、`just ci` 检查门新增 graph 面
- **system-lint 新检查：tool-surface-parity**（`mcp.rs` 注册工具 ↔ README 工具表集合相等）
- **写面 dispatch 集成测试 8→17**：vm_power 幂等跳过/confirm 门/403 上报、snapshot 创建 dry-run→执行/回滚/删除端点/点段注入墙、backup 列表/dry-run、firewall action_rule→action 映射、vm_delete 运行中拒绝
- **HTTP 传输 Bearer 认证**：`[server].http_token` 设置后 `/mcp` 要求 `Authorization: Bearer <token>`；绑定非回环地址无 token 启动期拒绝（fail-closed）；`pve-mcp http --port-file <path>` 原子发布实际绑定端口

### Fixed

- **WMI 冷启动黑窗**：`Win32_Process.Create` 未类型化的启动信息被静默丢弃 → 全部走 serde 结构体 + typed API（DETACHED_PROCESS 真正生效）
- **Unix 冷启动死锁**：daemon 分离 spawn 用 `status()` 等待永不退出的子进程 → `ensure_daemon` 永不返回（Linux/macOS 所有入口冷启动卡死；三平台 CI 矩阵抓获）
- **`vm_agent_exec` 对受保护客户机软网关化**：保留 tier/vmid 检查，受保护成员改要求 `confirm=true`（原为硬拒绝）
- **token ACL 静默空**：403/401 错误消息改为可操作修复路径（点名 PVEAuditor + Propagate）；空 `vm_list` 结果带 ACL 提示（PVE 数据面 200+空数组与真空集群不可区分）

## [0.1.0] — 2026-11-28

### Added

- **17 个 MCP 工具**，三档划分：
  - 只读查询：`cluster_status` `vm_list` `vm_status` `vm_metrics` `vm_agent`（QGA osinfo/interfaces/ping）`storage_list` `task_status`
  - 受控操作（confirm 护栏 + dry-run 默认）：`vm_power` `vm_create`（模板克隆）`vm_delete` `vm_config` `snapshot_manage` `backup_manage`（vzdump）`firewall_manage`（guest 级规则）
  - 执行通道：`lxc_exec`（SSH root 通道）`vm_agent_exec`（QGA，受保护机 confirm）
- **daemon 架构**（know-mcp 形态）：探测-拉起-等就绪（`ensure_daemon`）、`daemon.lock` 原子单实例互斥 + 陈旧锁 PID 接管、管理面 JSON-per-line over TCP loopback、`admin.port` 原子写
- **双通道认证**：API Token 优先（`PVEAPIToken` header）+ 用户名密码 ticket（2h 续签 FSM）；自签证书可配 `verify_ssl = false`
- **品牌域类型**：`Vmid`/`NodeName`/`StorageName`/`SnapshotName`/`Upid` 等 newtype，三边界（MCP 参数/TOML 配置/API 响应）构造即校验；SnapshotName 拒绝点段注入（`..`、`../x`）
- **CLI（`pve-cli`）**：名词.动词形态（`cluster status|list`、`vm start|shutdown|stop|reboot|reset|suspend|resume|status|create|delete`、`daemon status|stop`），与 MCP 工具 1:1
- **安全面**：`protected_vmids` 硬墙（fail-closed）、破坏性操作 `confirm=true` 门、read_only tier、凭据红线（token secret 只经环境变量或 gitignored 配置）
- **测试**：67 测试（纯函数 + mock-PVE TLS 集成 + daemon e2e）；三平台（windows/ubuntu/macos）同伴轮全绿
- **CI/CD**：GitHub Actions 三平台矩阵检查门 + tag 触发发布（3 目标 tar.gz + sha256，无 macos-x64）

[Unreleased]: https://github.com/raystyle/pve-mcp/compare/v0.2.5...HEAD
[0.2.5]: https://github.com/raystyle/pve-mcp/compare/v0.2.4...v0.2.5
[0.2.4]: https://github.com/raystyle/pve-mcp/compare/v0.2.3...v0.2.4
[0.2.3]: https://github.com/raystyle/pve-mcp/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/raystyle/pve-mcp/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/raystyle/pve-mcp/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/raystyle/pve-mcp/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/raystyle/pve-mcp/releases/tag/v0.1.0
