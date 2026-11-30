# ADR-004 | Docker 封装 + 本地/远程双模式标杆

- 日期：2026-11-30
- 状态：实施中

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
| 1 Docker 封装 | 🔲 | 待 Dockerfile/compose/健康检查端点 |
| 2 远程模式 | 🔲 | http.rs 已有 Streamable HTTP + Bearer 门（v0.2.0）；补容器化与无守护进程形态适配 |
| 3 双模式标杆 | 🔲 | README 模式标杆节 |
| 4 lan-linux 部署 | 🔲 | 镜像构建 + 实例拉起 + 远程 MCP 实连验收 |

## 最终产物

（交付时回填）

## 是否满足需求

（交付时回填）
