---
name: fleet-standards
description: LAN MCP fleet（ohmymcp，原 mymcp）拍板标准与 pve-mcp 待办迁移
metadata:
  node_type: memory
  type: project
  originSessionId: 65518c10-7e85-47b1-b99c-441d430c1bbf
  modified: 2026-12-02T06:36:54.684Z
---

# fleet 标准（2026-12-02 拍板）

- 编队仓已更名 **ohmymcp**（原 mymcp；本地 clone 仍是 D:/repos/mymcp）。仓库描述定为 control plane 叙事（A 版原文，t62 已上线）
- **数据挂载标准**：宿主 `/opt/<name>/data` bind mount（直查直备）+ `~/srv/<name>/.env`（密钥 600），容器内挂点统一 `/data`
- **客户端接线约定**：`<NAME>_HOST` env 模式（GH_MCP_HOST / PVE_MCP_HOST / OO_HOST 已注册，ohmymcp README 51c17a9）
- watchtower 纯 label 模式守护编队（com.centurylinklabs.watchtower.enable=true，Docker 层过滤，compose 归属无关）

**Why**: 编队从单 compose 演进为 control plane 定位；标准统一后宿主路径可预测、密钥与数据分离。

**How to apply**: pve-mcp 侧待办（依赖 v0.2.6 tag 后执行）：
1. 宿主迁移：密钥 `pve-mcp-container.toml` → `~/srv/pve-mcp/`（600）；OTEL env 走 `~/srv/openobserve/clients/otlp.env` env_file
2. compose image 钉 `ghcr.io/raystyle/pve-mcp:0.2`（semver 标签 v0.2.6 起才存在）
3. OpenObserve 落库验收（本机只验到 OTLP sink）
4. **`/data` bind mount 豁免**（若用户接受）：本仓 `/data` 只放 daemon.lock + admin.port，持久化被 Dockerfile 注释明确拒绝——容器重建后旧 lock 的 pid 在新 pid 命名空间撞上存活进程（如 healthcheck 的 http-probe 子进程）时 takeover 拒绝，故障面不确定。若用户坚持统一挂载，须先改 daemon 锁逻辑加容器代际戳（代码活）

关联：[[work-state]]
