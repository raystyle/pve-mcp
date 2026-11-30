# 业界 CLI 自更新先例研究（2026-11-30）

> 触发：本仓 update "半新半旧安装" 事故（旧源 target/release 覆盖安装位，版本号不变故不可见）。研究 pve-mcp install/update 应抄什么。

## 三源判例

### 1. rustup（rust-lang/rustup，业界最重的自更新实现）

- **新字节永远来自下载的 release 工件，不来自 current_exe**：`rustup self update` 先下载 rustup-init 到 `$RUSTUP_HOME` 管理路径，再以"替换模式"运行**下载来的**二进制——更新源与运行镜像解耦，结构上不存在"旧源覆盖"（src/cli/self_update.rs 模块头注释）。
- Windows 删不掉运行中 exe → spawn 临时 `rustup-gc-$random.exe` 等 parent 退出后清理（windows.rs self_replace）。
- **自更新互斥锁**（stage.rs `SelfUpdateLock`，raw file lock）——并发 self update 串行化。
- 代理成对一致性：rustc/cargo 等代理是**同一 inode 的 hardlink**；替换主文件后**重建全部链接**（旧链接仍指旧 inode，必须重链）。

### 2. self_update crate（jaemk/self_update，Rust 生态标准自更新库）

- 单文件流：下载到系统 temp → 校验（checksum/release digest/签名，全在**替换前**）→ dest==运行镜像时走 `self_replace`，否则 Move。
- **运行中 exe 可被 rename**（unix + windows 均合法；锁在 inode 映射不在目录项）——self-replace 原语：旧镜像 rename aside → 新文件 rename 入位；Windows 下 aside 的旧镜像锁到进程退出，删除安排 best-effort，"残留不影响安装树"。
- 多文件/bundle 模式（specs/bundle-install.md BNDL-2-5）：**stash-and-rollback**——全部暂存 → 位移旧树到 stash → 暂存树入位；任一步失败**按序逆 rename 回滚**（MoveAll 语义，all-or-nothing；回滚 best-effort 且留日志）。
- 错误上下文：安装路径 IO 错误**带路径**（#112），可选 preflight 在下载前探测父目录 create+rename 权限。
- 已知局限（自承认）：self-replace 不清扫残留 `.relocated__` 尸体文件，"不建议启动时自动清理"。

### 3. pixi-sandbox 手写更新器 + crate 评估文档（backlog/docs/spikes/self-update/doc-14）

- **拒绝先于下载**（ownership 阶梯在任何字节移动前跑）。
- **确定性位移名 + 下轮清扫**：旧镜像 rename 为 `<name>.<product>-old-<version>`（确定性，非随机），`sweep_displaced` 在**每次 update 第一步**清扫陈旧 `-old-*` 兄弟文件——比 self-replace 的"OS 也许会清"严格更强。
- `ReplaceStrategy` 显式参数化（可在任一平台跑 unix/Windows 成对测试，24 个 replace 测试含 case_1/case_2 跨平台对）。
- 版本裁定在 resolver（remote release 为真相源）；94 测试映射表是"评估依赖替换自写面"的判例。

## 对照本仓现状（差距表）

| 关注点 | 业界做法 | pve-mcp 现状 | 差距 |
| --- | --- | --- | --- |
| 旧源覆盖 | 新字节来自下载的 release 工件（rustup/self_update） | update 拷 `current_exe`——源新旧只有操作者知道 | **结构性差距**（Tier 2） |
| 版本回读 | 替换前校验工件；版本裁定在 resolver | self-check 只跑 `--help` 退出码；**无 --version 旗标** | 可立即补（Tier 1a） |
| 原子替换 | rename 运行镜像合法 + temp+rename | temp+rename+重试已有（pnpm 形态） | 基本对齐 |
| 双文件成对 | stage-all → stash-all → 失败逆序回滚（MoveAll） | 逐文件顺序替换，第二个失败留混合对 | 可立即补（Tier 1b） |
| 自更新自指 | `is_same_file(current_exe, dest)` 判定 | 无判定：安装位跑 update 是纯 no-op 还报 done | 可立即补（Tier 1c） |
| 残留清扫 | 确定性名 + 下轮 sweep（pixi） | `.seq.staged` 随机名，失败自清但成功路径无全局 sweep | 可立即补（Tier 1d） |
| 并发互斥 | SelfUpdateLock 文件锁 | 无（单用户场景低风险） | 缓 |

## 分层吸收建议

**Tier 1（小改，建议本轮直接落）**

- a. `pve-mcp --version`（clap `#[command(version)]`）+ self-check 断言安装位回读版本 == 更新器自身 `CARGO_PKG_VERSION`——旧构建/混合对在版本回读上必然暴露（半新半旧事故的可判定收口）
- b. 成对交换：两文件**先全暂存**，再依次 rename；第二个失败时从确定性位移副本恢复第一个（MoveAll 的双文件特例，~30 行）
- c. `is_same_file(current_exe, dest)` 守卫：从安装位跑 update 时明确拒绝（"你更新的就是你自己——从新构建或 release 运行"）
- d. 位移名改确定性（`.pve-mcp-old`）+ update 开场清扫陈旧 staged/old 兄弟文件（pixi sweep 判例）

**Tier 2（结构性，需裁定）**

- e. **release 工件自更新**：`pve-mcp update` 默认从 GitHub Releases 下载对应平台 tar.gz + 校验 `.sha256` 旁文件 + 解包安装（rustup/self_update 同构）；本地位（target/release）拷贝降级为 `--from <path>` 开发模式。彻底消除旧源覆盖类；配合已发布的 sha256 资产是现成的。引入网络依赖（ureq 已在依赖树）。

## 引用

- rustup: src/cli/self_update.rs（模块头流程注释）、windows.rs（gc helper）、stage.rs（SelfUpdateLock）
- self_update: specs/bundle-install.md BNDL-2-5（stash-and-rollback）、specs/ref-update-pipeline.md、CHANGELOG
- pixi-sandbox: backlog/docs/spikes/self-update/doc-14（评估方法论 + sweep_displaced + ReplaceStrategy 参数化）
