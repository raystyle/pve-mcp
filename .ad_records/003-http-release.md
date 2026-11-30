# ADR-003 | HTTP 传输 + v0.2.0 改进积攒

- 日期：2026-11-28
- 状态：已完成（v0.2.0 于 2026-11-29 封版）

## 需求

v0.1.0 封版后进入改进积攒期：不再逐项立即封版，功能与修复攒到一批后打 `v0.2.0`。用户指令："这个功能再积攒一些改进准备放到下一个版本封版"（指 HTTP MCP 传输及其伴生改进）。

### 子需求

1. **HTTP MCP 传输**：Streamable HTTP（`pve-mcp http`，/mcp 端点），stdio/HTTP 双传输——✅ 交付
2. **know-mcp 结构对齐**：stdio/http 均 ensure_daemon 先行（首调用不在 initialize 内付冷启动）——✅ 交付
3. **token ACL 修正**：PVEAuditor 授 / 根（/nodes+/vms 作用域下 /cluster/resources 静默空）——✅ 集群侧修复 + 坑进战史表
4. **README 补齐**：安装部署指南、token 建法、MCP 接入、CLI 用法 + GitHub 仓库描述——✅ 交付
5. **积攒中**：后续改进继续入此 ADR 的进度表，攒批后 v0.2.0

## 进度状态

| 子需求 | 状态 | 证据 |
| --- | --- | --- |
| 1 HTTP 传输 | ✅ 交付 | http.rs；三步握手 + tools/list 16 工具 + tools/call 真数据实测 |
| 2 结构对齐 | ✅ 交付 | stdio/http 两入口 ensure_daemon 先行 |
| 3 token ACL | ✅ 交付 | pvebot-ro@pve!mcp2 授 / 根；坑进 rust-dev.md 战史表 + toml 注释 |
| 4 README/描述 | ✅ 交付 | 安装/token/MCP 接入/CLI 全链指南；仓库描述已设 |
| 5 v0.2.0 封版 | ✅ 完成 | tag v0.2.0（2026-11-29）：四候选全清 + CHANGELOG 定版 + 版本号 bump；触发条件"改进批成型"达成 |

## 积攒清单（v0.2.0 候选，随用随记）

| 候选项 | 来源 | 状态 |
| --- | --- | --- |
| 写面 dispatch arms 集成测试补齐（backup/firewall/power 写路径） | mock 套件已有 403 端点 | ✅ 2026-11-29 交付（dispatch_mock_test 8→17：power 幂等/gate/403 流、snapshot 三动作+注入墙、backup list/dry-run、firewall create 映射、vm_delete running 拒绝；mock 加写入记录器） |
| ACL 静默空的读面上报改进（403 与空列表区分） | token ACL 坑 | ✅ 2026-11-29 交付（实判定：403 本就 Err 上报；事故是 PVE 数据面 200+空数组——vm_list 空结果带 ACL hint 点名 PVEAuditor / 根修复；get_json 文档注释勘误；测试红绿配套） |
| HTTP 传输认证（当前 127.0.0.1 无鉴权，绑定非回环需加） | NANDI 先例 | ✅ 2026-11-29 交付（`[server].http_token` Bearer 门：route_layer 只罩 /mcp（chroma 判例）、401+WWW-Authenticate、token 在门前验证不落工具错误；非回环绑定无 token 启动期 fail-closed；config 校验 + http_auth_test 2 项（401/错/对 token + 拒启）红绿配套） |
| CHANGELOG.md（Keep a Changelog 形态，v0.1.0 + v0.2.0 双节） | 发布规范 | ✅ 2026-11-29 交付（Unreleased + 0.1.0 双节，compare 链接） |
| （封版附加）Unix 冷启动死锁修复 | 三平台 CI 矩阵抓获 | ✅ spawn_daemon_detached unix 分支 status() 等永不退出的 daemon → spawn()+drop 真分离 |
| （封版附加）tool-surface-parity lint + system-graph | loop × graph 轮 | ✅ lint 第 11 项 + graph 进 just ci |
| （封版附加）daemon status 虚报 tools 数 | 封版终验 | ✅ 移除硬编码 17（权威面是 MCP tools/list） |

## 最终产物

| 产物 | 路径 | 一句话 |
| --- | --- | --- |
| HTTP 传输 | crates/pve-server/src/http.rs | StreamableHttpService + LocalSessionManager |
| 对齐 | crates/pve-server/src/mcp.rs + main.rs | ensure_daemon 先于 MCP 握手 |
| ACL 坑 | rust-dev.md 战史表 + pve-mcp.toml 注释 | PVEAuditor 授 / 根 |
| README | README.md | 安装/token/接入/CLI 全链指南 |
| 仓库描述 | GitHub repo description | 17 工具 + 护栏 + token + 自部署 |

## 是否满足需求

**满足**（2026-11-29 判定）：HTTP 传输 + 结构对齐 + token ACL + README 四子需求全交付；v0.2.0 积攒四候选全清（写面测试 81 绿、ACL 上报、HTTP 认证、CHANGELOG），封版附加三件（Unix 死锁修复、parity lint、tools 数勘误）；三平台 CI 矩阵全绿后才打 tag。封版过程本身验证了"积攒后批量封版"节奏：两个真产品 bug（Unix 死锁、WMI 黑窗回归面）由覆盖套件与三平台矩阵抓获。

## 追加：v0.2.1 缺陷修复封版（2026-11-29）

- **需求**（用户指令）："review 下还有类似 bug 么" → 同族排查收敛后用户裁定根因为"API 业务契约、品牌契约问题没有做好" → 自省轮三层吸收（ExecStatus 类型边界 / 真实样本钉 mock / clippy 封 as_bool）→ "测试完备后就封新版，本机安装更新"
- **交付**：vm_agent_exec inconclusive 修复（数字 exited + 明文 out-data）、类型化边界 + 样本重放 mock + as_bool 封禁、403 消息点名 GuestAgent.Unrestricted；85 测试 / 11 lint / CI 三平台绿
- **产物**：v0.2.1 tag + release 资产；本机 `pve-mcp update`；战史坑表 +2 行（QGA 三形态坑、clippy cache 陷阱）

## 追加：v0.2.2 封版（2026-11-30）

- **需求**（用户指令）："看看业界先例如何更新" → 先例研究（rustup/self_update/pixi，`.research/install-update/`）→ Tier 2 裁定"2"：update 改 release 工件自更新；t4b 需求 vm agent-exec 动词；"封"
- **交付**：release 自更新（sha256 校验 + 成对回滚 + 版本回读断言）、`--from` 本地模式、pve-cli `vm agent-exec` 动词、双面 `--version`；顺带发现 release.yml pve-cli 分支死代码（tarball 单二进制 = rustup 形态）
- **验收**：四平台覆盖轮（win / mac / linux×2，lan-linux 顶替失联 lan-ubuntu 后 lan-ubuntu 复活补跑）85 测试 / 11 lint / 0 STALE 全绿；release 模式红路径（v0.2.1 pve-cli 无 --version → 拒装回滚）实测
- **产物**：v0.2.2 tag + release 资产
