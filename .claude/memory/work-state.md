---
name: work-state
description: pve-mcp 当前工作状态快照（阶段、已完成、下一步）
metadata:
  node_type: memory
  type: project
  modified: 2026-12-05T12:11:50.395Z
  originSessionId: 65518c10-7e85-47b1-b99c-441d430c1bbf
---

# 工作状态（2026-12-05 更新）

- 阶段：v0.2.6 已发布；**remote 容器已从 ohmymcp 舰队拆栈，归本仓自管**
  （2026-12-05 cutover，判例同 openobserve：舰队侧 stop+rm → 本仓 compose up，
  container_name pve-mcp + 8766 无缝衔接）
- compose 源文件：**仓内 `deploy/lan-linux/compose.yml`**（部署位
  ~/srv/pve-mcp/docker-compose.yml，逐字同源；config/.env 路径零迁移）
- 遥测 org 切换（2026-12-05，t79 裁定）：OTLP endpoint default → **pve_mcp**
  （org 名下划线判例）；OTEL_RESOURCE_ATTRIBUTES 加 `project=pve-mcp`；
  service_name/headers 不变；retention 0；老数据不迁自然滚出
- OO 验收（2026-12-05 t79 对账通过）：pve_mcp org 实收
  `pve_mcp_admin_requests`（1h 窗 10 行）；default org 无回流。
  streams doc_num=0 是压实滞后判例——对账以各面实查为准
  （metrics 走 Prometheus 面，traces/logs 走 `_search?type=traces` /
  logs SQL；三面的 `default` 流名都是 `default`）。span 落库后三信号全绿：
  metrics 计数 26、traces 双 span、logs info 事件。
  SDK 0.32 `Resource::builder()` 默认含 EnvResourceDetector——
  OTEL_RESOURCE_ATTRIBUTES 无需代码即生效（已核 registry 源码）
- 查询通道注意：harness openobserve-mcp 绑定 `${OPENOBSERVE_ORG:-default}`，
  default org 看不到 pve_mcp org 的流；直查用 env 凭据 curl
  `/api/pve_mcp/streams`。OTLP env 语法 `Authorization=Basic`，
  拼 HTTP header 须改 `Authorization: Basic`
- 验收要点（旧）：空流量时 periodic reader 导出空数据、OO 不建流——
  需真实工具调用触发；容器日志无 otel 字样是 EnvFilter 默认 warn 过滤，非缺陷
- 遗留：无（span 落库 2026-12-05 已闭环）
- **span 落库闭环（2026-12-05）**：根因是遥测开时 EnvFilter 默认 warn，
  吃掉 info 级 `pve_mcp_admin_request`/`pve_mcp_tool_call` span；
  修复 `observe.rs` install_registry 默认改 info（RUST_LOG 仍可覆盖，
  遥测关路径保持 warn）——commit 27d41b6。现网 0.2.x 镜像经宿主
  .env `RUST_LOG=info` 等效生效；traces 面实收两个 span 名带时长
- 代码：88 测试全绿；17 工具/16 动词三面同源；
  遥测 span/counter 挂 handle_admin 汇点
- 下一步候选：无挂账（watchtower 退役、span 落库均闭环）
- **watchtower 已退役**（2026-12-05 用户裁定删除）：发版道变为宿主手动
  `docker compose pull && up -d`；enable 标签已从 deploy compose 与
  compose.example.yaml 清除（部署位已同步重建，healthy）
- Windows 本地模式遥测边界：daemon 经 WMI 拉起不继承会话 env，OTEL 变量须机器级
  （刻意不 echo 命令行——HEADERS 带凭据）

关联：[[decisions-pending]]、[[fleet-standards]]
