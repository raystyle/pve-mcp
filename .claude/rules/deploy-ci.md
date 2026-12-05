---
paths:
  - ".github/workflows/**"
  - "deploy/**"
  - "compose.example.yaml"
  - "Dockerfile"
  - "tools/*.mjs"
---

# CI 与部署面规则（workflow / compose / 容器 / CI 脚本）

- workflow 只引用仓内存在的脚本；消融或改名 `tools/*` 时同步 grep
  `.github/workflows/`（判例：system-lint.mjs 删除后 ci.yml 悬空，
  main CI 连红两笔未察觉）
- release 面事实：tests-first 门先行，镜像推送依赖测试通过；
  semver 标签 `0.2.x`/`0.2`/`0`/`latest`；amd64-only——加 arm64
  只许随版本升，禁回溯改已推 tag
- compose 双面同源：`deploy/lan-linux/compose.yml` 是源，部署位
  `~/srv/pve-mcp/docker-compose.yml` 逐字一致；改源必 scp 同步到
  部署位再 `docker compose up -d` 重建验证
- compose 与 env 零内联凭据：token secret、bearer 只走 env_file
  （600）或只读挂载 config，绝不写进 compose 正文
- 容器更新道：宿主 `docker compose pull && up -d`（watchtower 已退役，
  推新 digest 不自动拉起）
- cutover 时序（判例同 openobserve）：先停并删旧容器，再起新——
  同 container_name 同端口禁并存
- `tools/*.mjs` 只做 CI 可跑检查：无仓外依赖、不依赖 harness-call
  （harness-call 是本机工具，CI 环境不存在）；结构对拍以
  `.claude/evo.json` 为准
- 容器 HEALTHCHECK 每 30s 起子进程：任何 probe 路径必须纯读、
  零副作用、不 import 主模块（quake-mcp 坑史：probe 误清任务）
