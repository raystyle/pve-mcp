---
name: pve-host-users
description: lan-pve 双用户分界与派活 login-env 判例（root 运维面 / ray 运行面）
metadata:
  node_type: memory
  type: project
  originSessionId: 4069a283-c420-400a-97c4-c08e6ce88c5e
  modified: 2026-12-05T12:43:56.856Z
---

# lan-pve 双用户判例（2026-12-05 用户裁定）

- **root = 运维面**：docker / systemd / pvecm / pct（lxc_exec 工具面即此道：
  ssh lan-pve root 通道 → pct exec）
- **ray = 运行面**：claude / fnm / node（uid 1000，home 有 fnm multishell PATH）
- **派活铁律**：root 会话里派 ray 侧命令必须 login 语义——
  `sudo -iu ray bash -lc "…"`（等价 `runuser -l ray -c "…"`）；
  裸 `runuser`/`sudo -u` 继承 root env，fnm/node PATH 串台是历史故障根因
- 三形实测全绿：`sudo -iu` / `runuser -l` / `env -i HOME=… bash -lc`（兜底，啰嗦不用）

**Why**: root 与 ray 的登录环境不同（fnm/nvm/uv 的 PATH 从用户 profile 来）；
切换时不带 login env 就把 root env 泄给目标用户，命令解析错位。

**How to apply**: 对 lan-pve 的运维操作若需触 ray 侧（重启 claude 会话、
查 node 服务），一律 `sudo -iu ray bash -lc` 包装；仓内 `lxc_exec` 工具面
走 root+pct，不受此条影响（容器内进 guest 不是切宿主用户）。
判例已录 CLAUDE.md 纪律红线。

关联：[[work-state]]
