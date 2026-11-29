---
name: decisions-pending
description: 待用户确认/待办的决策项
metadata:
  node_type: memory
  type: project
  originSessionId: 4c157d31-8ac3-4802-b05d-514d1319b0f9
  modified: 2026-11-28T15:28:56.947Z
---

# 决策待确认（2026-11-28 清账）

1. **v0.2.0 封版触发**（ADR-003）：候选清单（写面 dispatch 测试 / ACL 静默空上报改进 / HTTP 传输认证 / CHANGELOG）攒批成型后打 tag，待用户点名收口
2. **untracked `.mcp.json` 是否进 git**：三仓项目级接入均 untracked（含本仓自身）；若要模板化进 git 需用户裁定（当前 README 已写接入指南，算覆盖）

（历史项已清账：ADR-001/002 均确认写入并实施中；git init/推送/v0.1.0 发布均完成；功能面清点完成 → 17 工具交付）

关联：[[work-state]]
