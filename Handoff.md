# ktrace 开发交接

更新于 2026-12-12，工作分支为 `cortex`。先读 [AGENTS.md](AGENTS.md)，再看本页的构建环境与代码入口。

已完成 KPM、CLI 和 Cortex 的 Release 构建。设备上未加载或切换 KPM，实际采集性能和完整性仍待确认。当前没有安排合并到 `main`。

## 换电脑后从这里继续

在已有仓库中先执行 `git status -sb`，确认本机改动已妥善保留，再同步分支。

```sh
git fetch origin
git switch cortex
git pull --ff-only origin cortex
git log -3 --oneline
```

如果本地与远端已分叉，先查看 `git log --left-right --oneline HEAD...origin/cortex`，保留两边的工作。原始日志、分析归档、构建目录和设备端文件不会随 Git 同步。

| 提交 | 内容 |
| --- | --- |
| `ad40a8a` | 本次重构前的对照版本 |
| `9fbc1fd` | kernel 状态统计、CLI 重构、文件保护 |
| `0b29189` | Cortex 分析工具、工作区交互 |
| `1e447a8` | 本轮同步点，新版 kernel 和 user 的构建基线 |

## 本地构建

- **Android** 使用 NDK r28c（28.2.13676358）、Clang 19.0.1、CMake 4.4.2 和 Ninja 1.13.2，目标为 `arm64-v8a`、API 24、Release。外部 KernelPatch 为 `cccf06f`，路径由 [KP_DIR](kernel/CMakeLists.txt) 指定。换机器后重新配置 CMake。
- **Cortex** 使用 Rust 1.100.0 和 Node.js 26.13.0。首次在仓库根目录运行 `npm --prefix cortex/gui ci`，之后用 `npm --prefix cortex/gui run release` 构建前端、桌面端和 CLI。该命令启用 Tauri 的 `custom-protocol`，将前端资源嵌入桌面程序。Windows 下可直接运行 `cortex/target/release/cortex-gui.exe` 和 `cortex/target/release/cortex.exe`。
- **Windows 归档** 使用数据区外的单字节锁，避免写入批注时阻塞正文读取。支持覆盖保存已打开的归档。

## 输出与兼容性

状态结构前 96 字节、KTR 元数据前 48 字节和 40 字节记录头保持兼容。

- 新版状态可用时，核对 `produced`、`received` 和 `bytes`。三者分别表示产出、接收和写入的正文大小，均不包括文件头和文件尾。相等只能证明字节数对得上。旧版返回 `accounting=unavailable` 时，不能把缺失值当作零。
- `total_steps` 与文件记录数的统计口径不同。单条指令可伴随快照记录。还需核对 `dropped` 的指令与快照分项、`slot_failures`、`record_errors`、`loop_breaks` 和 `reason`。循环上限触发会标记为未完成。
- CLI 先写同目录临时文件，完成校验、同步和关闭后才替换目标。旧文件和新文件会暂时同时占用空间。失败时检查退出码、标准错误和 `.partial.*`，原路径可能仍是上一次的文件。单个库的符号不可用会打印警告。

## Cortex 分析与归档

- 新保存的 ATR 使用 `CORTATR5`，保留采集状态、记录分段、内存访问类型、未知值和字符串出现信息。打开 ATR 1–4 时需要同目录的原始 KTR，核对文件头和大小后重建索引。建议另存新版归档，避免重复重建。旧索引的静态 SO 数据需重新附加。
- `Observed` 表示直接记录，`Derived` 表示从记录计算，`Inferred` 表示根据历史或有限证据推断，`Unknown` 表示证据不足。内存视图显示当前线程在本段内截至选中步骤的已知字节。跨日志的路径和偏移匹配无法证明模块构建版本一致。
- Trace 与 Control Flow 共用 `Self only` 和 `With callees` 两种范围。调用点属于调用者，未记录函数体的节点保留调用次数，执行步数为零。拆分后的 KTR 用单独的子集元数据保存步数和截取状态，无法分摊的采集统计保留为未知。

### 分析工作区

- 从 Analysis 菜单打开 Profiler、Timeline、Invocations、Diagnostics 和 Workspace。Profiler 的 Flame graph 按累计执行步数展示调用栈。按线程、模块或函数分组时，Self 为自身步数，Inclusive 对同组递归区间去重，分布统计使用每次调用的自身步数。勾选统计行后可导出 CSV 或 JSON，未勾选时导出当前筛选结果。导出需要新文件名。
- Timeline 默认使用各线程的步骤序号。拖动选择区间，双击定位，Selection 放大。Trace、Functions 和 Profiler 共享选区。Functions 显示与区间相交的调用，Profiler 裁剪到选区。灰色虚线标记记录分段。按需扫描时间戳后标记不连续位置，时间戳有效的线程可切换时间轴。时钟间隔包含调度等影响。
- 函数右键可设置比较基准，查看调用者与被调用者、实例直方图和两次调用的路径差异。High 表示包含步数高于第三四分位数加 1.5 倍四分位距，基于至少四次未裁剪且有记录的调用估算。基本块数按需计算。Diagnostics 的未确认退出仅表示缺少返回或栈展开证据。
- 条件预设、命名视图、最近一次线程和 Trace 位置按文件保存在本机。使用 Alt+左右键回退或前进。固定的搜索结果标签页仅保留在当前会话。分析缓存不写入归档，已有的控制流缓存与批注仍按原规则保存。采集协议和 ATR v5 布局不变。
- Rust 统计与时间线位于 `core/src/engine/profile/` 和 `core/src/engine/timeline.rs`，Tauri 接口位于 `gui/tauri/src/reports.rs`，界面位于 `gui/ui/reports/`。

## 代码入口与设计约定

- **Kernel / User** 各自维护 `include/abi.h`，变更时核对两份布局。状态统计见 [kernel/src/trace/session.c](kernel/src/trace/session.c) 和 [kernel/src/ring.c](kernel/src/ring.c)。
- **CLI** 从 [user/main.c](user/main.c) 分派命令。`user/src/` 下的 `options.c`、`config.c` 和 `session.c` 负责参数、配置和会话。`writer.c`、`output.c`、`trailer.c` 和 `report.c` 负责异步写入、文件替换、元数据和最终报告。
- **Cortex** 已有同函数多次调用拆分、按线程回放、ARM64 反汇编、内存访问还原、映射与符号解析、调用图。本次同步了控制流图与归档缓存、循环和热点、控制依赖、动态切片导出、Trace Diff、条件搜索、书签、备注及函数别名。
- **界面** 操作优先放在对应对象的右键菜单。复用已有选择器、弹窗和缩放控件，复查窄面板、长文本、主题切换和大文件场景。
