---
name: fleet-standards
description: LAN MCP fleet（ohmymcp）标准沿革与 pve-mcp 拆栈自管现状
metadata:
  node_type: memory
  type: project
  originSessionId: 65518c10-7e85-47b1-b99c-441d430c1bbf
  modified: 2026-12-05T11:43:48.110Z
---

# fleet 标准与拆栈现状（2026-12-05 更新）

- **ohmymcp 舰队已交割淘汰**（2026-12-05，t7d 周知）：各服务拆栈归各仓自管；
  pve-mcp cutover 完成（判例同 openobserve：先停舰队侧再起自家 compose，
  container_name + 端口无缝衔接；watchtower 纯 label 模式跨 compose 生效）
- pve-mcp 部署形态：仓内 `deploy/lan-linux/compose.yml` 为源，部署位
  ~/srv/pve-mcp/docker-compose.yml；config（~/srv/pve-mcp/config/）与 .env
  路径沿用舰队时代，零迁移
- **watchtower 已退役**（2026-12-05 用户裁定删除）：容器更新全走手动
  `docker compose pull && up -d`；enable 标签已清（仓内 + 部署位同步）
- 历史标准（舰队时代拍板，拆栈后仍有效的形态约定）：
  - 密钥分离：`~/srv/<name>/.env`（600）+ config 只读挂载
  - pve-mcp 无持久状态：不适用 /opt/<name>/data + /data bind mount 标准
    （lock/port 文件是每进程的；曾评估加容器代际戳，用户未要求，不做）
  - 客户端接线：`<NAME>_HOST` env 模式（PVE_MCP_HOST 已注册）
- 遥测：OpenObserve 已拆栈归 ccoe 运维面（2026-12-04）；
  pve-mcp 遥测落 **pve_mcp org**（2026-12-05 起，t79 裁定服务各自独立 org）

**Why**: fleet 从单 compose 演进为 control plane 后又解散，各仓自管
compose 与密钥；形态约定（密钥分离、label 接线）延续。

**How to apply**: 本仓改部署形态时以 `deploy/lan-linux/compose.yml` 为源、
scp 到部署位生效；勿回填舰队 compose。查遥测走 pve_mcp org。

关联：[[work-state]]
